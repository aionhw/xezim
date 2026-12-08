//! xezim-wave: native viewer for FST dumps.
//!   xezim-wave dump.fst              open a dump
//!   xezim-wave design.sv [args...]   run `xezim --fst <tmp> design.sv args...`, then open it
mod cmd;
mod ctl;
mod model;
mod view;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use model::{Radix, Scope, Wave, format_value, is_unknown};
use view::{Line, PALETTE, Row, View};

const ROW_H: f32 = 24.0;
const RULER_H: f32 = 22.0;

struct App {
    wave: Wave,
    path: String,
    view: View,  // rows (signals, dividers) and their colour, name, group, radix
    t0: f64,     // left edge of the view, in time units
    per_px: f64, // time units per pixel
    cursor: Option<u64>,
    queue: std::collections::VecDeque<String>, // console lines waiting to run (a script, or typed while running)
    ctl: Option<ctl::Ctl>,                     // run control of the simulation, with -i
    log: Vec<String>,                          // console output
    input: String,                             // console input line
    history: Vec<String>,
    hist_pos: Option<usize>,
    startup_do: Option<String>, // -do <file>, run on the first frame
    marker: Option<u64>,        // second cursor (shift+click); the toolbar shows the delta
    last_search: Option<(usize, Vec<u8>)>, // signal and bit string, for n / Shift+N
    analog_range: std::collections::HashMap<usize, (usize, f64, f64)>, // signal -> (changes seen, min, max)
    drag_block: Option<std::ops::Range<usize>>, // a whole group being dragged
    range_start: Option<f64>, // time where a drag on the ruler began: zoom to the range
    menu_header: bool,        // the menu is for a group header, not a row
    layout: Option<std::path::PathBuf>, // where this design's window layout is remembered
    drag_row: Option<usize>,  // row being dragged to reorder
    selected: Option<usize>,  // signal index; Tab / Shift+Tab step through its changes
    sel_row: Option<usize>,   // the selected row (a signal or a divider), an index into view.rows
    menu_row: Option<usize>,  // the row the right-click menu is for
    edit_text: String,        // the menu's name / divider text box
    edit_group: String,       // the menu's group text box
    filter: String,
    err: String,
    child: Option<std::process::Child>, // the simulation, when we started it
    follow: bool,
    view_w: f32,
    needs_fit: bool, // fit to the real window width on the first frame
    touched: bool,   // the user zoomed or panned: follow keeps the zoom instead of refitting
    last_poll: std::time::Instant,
}

impl App {
    fn new(path: String, child: Option<std::process::Child>) -> Result<App, String> {
        let wave = Wave::open(&path)?;
        let span = (wave.end - wave.start).max(1) as f64;
        let first = wave.initial_signals(32); // start with something to look at
        Ok(App {
            t0: wave.start as f64,
            per_px: span / 900.0,
            wave,
            path,
            view: View {
                rows: first.into_iter().map(Row::Sig).collect(),
                ..Default::default()
            },
            cursor: None,
            queue: Default::default(),
            ctl: None,
            log: vec![],
            input: String::new(),
            history: vec![],
            hist_pos: None,
            startup_do: None,
            marker: None,
            last_search: None,
            analog_range: Default::default(),
            drag_block: None,
            range_start: None,
            menu_header: false,
            layout: None,
            drag_row: None,
            selected: None,
            sel_row: None,
            menu_row: None,
            edit_text: String::new(),
            edit_group: String::new(),
            filter: String::new(),
            err: String::new(),
            follow: child.is_some(),
            child,
            view_w: 900.0,
            needs_fit: true,
            touched: false,
            last_poll: std::time::Instant::now(),
        })
    }

    fn reload(&mut self) {
        match Wave::open(&self.path) {
            Ok(w) => {
                let old = &self.wave;
                let sel = self.selected.map(|i| old.signals[i].path.clone());
                let find = |n: &str| w.signals.iter().position(|s| s.path == n);
                self.view.remap(&|i| old.signals[i].path.clone(), &find);
                self.selected = sel.as_deref().and_then(find);
                self.sel_row = self
                    .selected
                    .and_then(|s| self.view.rows.iter().position(|r| *r == Row::Sig(s)));
                self.menu_row = None;
                self.wave = w;
                self.err.clear();
            }
            Err(e) => self.err = e,
        }
    }

    fn radix_of(&self, idx: usize) -> Radix {
        self.view.radix_of(idx)
    }

    /// Select a row (a signal or a divider); Tab, r and d follow the selected signal.
    fn select_row(&mut self, row: usize) {
        self.sel_row = Some(row);
        self.selected = match self.view.rows.get(row) {
            Some(Row::Sig(s)) => Some(*s),
            _ => None,
        };
    }

    fn running(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }

    /// Live update: when the dump file grew, pull in the new changes.
    fn poll(&mut self) {
        if self.wave.file_changed() {
            match self.wave.refresh() {
                Ok(()) => self.err.clear(),
                Err(e) => self.err = e, // a half-written moment: retried on the next poll
            }
            if self.follow {
                if self.touched {
                    let w = self.view_w as f64 * self.per_px;
                    self.t0 = (self.wave.end as f64 - w * 0.95).max(self.wave.start as f64);
                } else {
                    self.needs_fit = true; // until you zoom, the whole run stays in view
                }
            }
        }
    }

    /// Move the cursor to the next/previous change (`edge` None) or rising/falling
    /// edge (`Some(true)`/`Some(false)`) of the selected signal.
    fn step_change(&mut self, forward: bool, edge: Option<bool>) {
        // No signal selected yet: take the first one shown, so Tab always does something.
        let Some(idx) = self.selected.or(self.view.sigs().first().copied()) else {
            return;
        };
        self.selected = Some(idx);
        let here = self.cursor.unwrap_or(self.t0.max(0.0) as u64);
        let Ok(ch) = self.wave.changes(idx) else {
            return;
        };
        let target = match edge {
            None => model::step_change(ch, here, forward),
            Some(rising) => model::step_edge(ch, here, forward, rising),
        };
        if let Some(t) = target {
            self.cursor = Some(t);
            let (lo, hi) = (self.t0, self.t0 + self.view_w as f64 * self.per_px);
            if (t as f64) < lo || (t as f64) > hi {
                // off screen: centre it
                self.t0 = t as f64 - self.view_w as f64 * self.per_px / 2.0;
            }
        }
    }

    /// Scroll so that time `t` is on screen (centred when it is not).
    fn reveal(&mut self, t: u64) {
        let (lo, hi) = (self.t0, self.t0 + self.view_w as f64 * self.per_px);
        if (t as f64) < lo || (t as f64) > hi {
            self.t0 = t as f64 - self.view_w as f64 * self.per_px / 2.0;
        }
    }

    fn matching(&self, pat: &str) -> Vec<usize> {
        (0..self.wave.signals.len())
            .filter(|&i| cmd::matches(pat, &self.wave.signals[i].path))
            .collect()
    }

    /// Run one console line; results go to the log.
    fn exec(&mut self, line: &str) {
        use cmd::{Cmd, Zoom};
        let c = match cmd::parse(line) {
            Ok(c) => c,
            Err(e) => return self.log.push(format!("error: {e}")),
        };
        let ts = self.wave.timescale_exp;
        let time = |s: &str| cmd::parse_time(s, ts);
        let res: Result<(), String> = (|| {
            match c {
                Cmd::Nop => {}
                Cmd::Help => self.log.extend(cmd::HELP.lines().map(String::from)),
                Cmd::Echo(t) => self.log.push(t),
                Cmd::AddWave {
                    pat,
                    radix,
                    color,
                    label,
                    group,
                    format,
                    height,
                } => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    let color = color
                        .map(|c| view::parse_color(&c).ok_or(format!("unknown color '{c}'")))
                        .transpose()?;
                    if label.is_some() && m.len() > 1 {
                        return Err(
                            "add wave -label: the pattern matches more than one signal".into()
                        );
                    }
                    for &i in &m {
                        self.add(i);
                        if let Some(r) = radix {
                            self.view.radix.insert(i, r);
                        }
                        if let Some(c) = color {
                            self.view.color.insert(i, c);
                        }
                        if let Some(l) = &label {
                            self.view.alias.insert(i, l.clone());
                        }
                        match format.as_deref() {
                            Some("analog-step" | "analog") => {
                                self.view.analog.insert(i);
                            }
                            Some("literal") => {
                                self.view.analog.remove(&i);
                            }
                            Some(f) => {
                                return Err(format!("add wave -format: unknown format '{f}'"));
                            }
                            None => {}
                        }
                        if let Some(h) = height {
                            self.view.set_height(i, h);
                        }
                        if group.is_some() {
                            self.view.set_group(i, group.clone());
                        }
                    }
                    self.log.push(format!("{} signal(s) added", m.len()));
                }
                Cmd::WaveHeight { pat, px } => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    for i in m {
                        self.view.set_height(i, px);
                    }
                }
                Cmd::WaveAnalog { pat, on } => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    for i in m {
                        if on {
                            self.view.analog.insert(i);
                        } else {
                            self.view.analog.remove(&i);
                        }
                    }
                }
                Cmd::Search {
                    pat,
                    value,
                    backward,
                } => {
                    let m = self.matching(&pat);
                    if m.len() != 1 {
                        return Err(format!(
                            "search: '{pat}' must match exactly one signal ({} do)",
                            m.len()
                        ));
                    }
                    let idx = m[0];
                    let width = self.wave.signals[idx].width as usize;
                    if width == 0 {
                        return Err("search: not for real-valued signals".into());
                    }
                    let bits = model::parse_value(&value, self.radix_of(idx), width)?;
                    self.last_search = Some((idx, bits));
                    self.repeat_search(!backward);
                }
                Cmd::AddDivider(text) => self.view.rows.push(Row::Div(text)),
                Cmd::WaveClear => {
                    self.view.rows.clear();
                    self.selected = None;
                    self.sel_row = None;
                }
                Cmd::WaveColor { pat, color } => {
                    let c = view::parse_color(&color).ok_or(format!("unknown color '{color}'"))?;
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    for i in m {
                        self.view.color.insert(i, c);
                    }
                }
                Cmd::WaveRename { pat, label } => {
                    let m = self.matching(&pat);
                    if m.len() != 1 {
                        return Err(format!(
                            "wave rename: '{pat}' must match exactly one signal ({} do)",
                            m.len()
                        ));
                    }
                    self.view.alias.insert(m[0], label);
                }
                Cmd::WaveGroup { pat, name } => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    for i in m {
                        self.view.set_group(i, name.clone());
                    }
                }
                Cmd::WriteWave(file) => {
                    std::fs::write(&file, self.export_do(true))
                        .map_err(|e| format!("{file}: {e}"))?;
                    self.log.push(format!("wrote {file}"));
                }
                Cmd::DeleteWave(pat) => {
                    let m = self.matching(&pat);
                    self.view
                        .rows
                        .retain(|r| !matches!(r, Row::Sig(i) if m.contains(i)));
                    if self.selected.is_some_and(|s| m.contains(&s)) {
                        self.selected = None;
                    }
                    self.sel_row = None;
                }
                Cmd::SetRadix { pat, radix } => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    for i in m {
                        self.view.radix.insert(i, radix);
                    }
                }
                Cmd::Zoom(Zoom::Full) => self.needs_fit = true,
                Cmd::Zoom(z @ (Zoom::In | Zoom::Out)) => {
                    let at = self
                        .cursor
                        .map_or(self.t0 + self.view_w as f64 * self.per_px / 2.0, |c| {
                            c as f64
                        });
                    self.zoom_at(at, if z == Zoom::In { 2.0 } else { 0.5 });
                }
                Cmd::Zoom(Zoom::Range(a, b)) => {
                    let (a, b) = (time(&a)?, time(&b)?);
                    if b <= a {
                        return Err("zoom range: end must be after start".into());
                    }
                    self.touched = true;
                    self.t0 = a as f64;
                    self.per_px = (b - a) as f64 / self.view_w.max(100.0) as f64;
                }
                Cmd::Cursor(t) => {
                    let t = time(&t)?;
                    self.cursor = Some(t);
                    self.reveal(t);
                }
                Cmd::Marker(t) => {
                    let t = time(&t)?;
                    self.marker = Some(t);
                    self.reveal(t);
                }
                Cmd::Examine(pat) => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    if let Some(c) = self.ctl.as_mut().filter(|c| c.state.is_paused()) {
                        // live values
                        for i in m {
                            c.examine(&self.wave.signals[i].path)?;
                        }
                        return Ok(());
                    }
                    let at = self.cursor.unwrap_or(self.wave.end);
                    for i in m {
                        let r = self.radix_of(i);
                        let path = self.wave.signals[i].path.clone();
                        let v = self
                            .wave
                            .changes(i)?
                            .iter()
                            .rev()
                            .find(|c| c.0 <= at)
                            .map(|c| format_value(&c.1, r));
                        self.log.push(format!(
                            "{path} = {}",
                            v.unwrap_or_else(|| "(no value yet)".into())
                        ));
                    }
                }
                Cmd::Do(file) => {
                    let text =
                        std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
                    if self.queue.len() + text.lines().count() > 100_000 {
                        return Err("do: script too large or recursive".into());
                    }
                    // Ahead of whatever is queued, in order, so a `run` inside it waits its turn.
                    for l in text.lines().rev() {
                        self.queue.push_front(l.to_string());
                    }
                }
                Cmd::Run(t) => {
                    let ticks = if t == "-all" { None } else { Some(time(&t)?) };
                    let ctl = self.ctl.as_mut().ok_or(
                        "run: no simulation under control (start with xezim-wave -i design.sv)",
                    )?;
                    ctl.run(ticks)?;
                    self.log.push(format!(
                        "running{}",
                        ticks.map_or(" to the end".into(), |_| format!(" {t}"))
                    ));
                }
                Cmd::Now => match &self.ctl {
                    Some(c) => {
                        let t = c.state.time();
                        self.log.push(format!("now = {}", self.wave.time_label(t)))
                    }
                    None => return Err("now: no simulation under control".into()),
                },
            }
            Ok(())
        })();
        if let Err(e) = res {
            self.log.push(format!("error: {e}"));
        }
    }

    /// Run queued console lines. One that needs the simulation (run, examine, now)
    /// waits, with the lines behind it, until the simulation has paused.
    fn pump(&mut self) {
        while let Some(l) = self.queue.front() {
            let running = self.ctl.as_ref().is_some_and(|c| c.state.is_running());
            if running && cmd::needs_sim(l) {
                break;
            } // only these wait; view commands never do
            let l = self.queue.pop_front().unwrap();
            self.exec(&l);
        }
    }

    /// Jump to the next (`forward`) or previous time the last searched signal has its value.
    fn repeat_search(&mut self, forward: bool) {
        let Some((idx, bits)) = self.last_search.clone() else {
            return self
                .log
                .push("search: nothing to repeat yet (search <signal> <value>)".into());
        };
        let here = self.cursor.unwrap_or(self.t0.max(0.0) as u64);
        let name = self.wave.signals[idx].name.clone();
        let found = self
            .wave
            .changes(idx)
            .ok()
            .and_then(|ch| model::find_value(ch, here, forward, &bits));
        match found {
            Some(t) => {
                self.cursor = Some(t);
                self.reveal(t);
                self.log.push(format!(
                    "{name} = {} at {}",
                    format_value(&bits, self.radix_of(idx)),
                    self.wave.time_label(t)
                ));
            }
            None => self.log.push(format!(
                "{name}: no {} change to that value",
                if forward { "later" } else { "earlier" }
            )),
        }
    }

    /// Zoom by `factor` (>1 zooms in), keeping time `t` at the same screen position.
    fn zoom_at(&mut self, t: f64, factor: f64) {
        self.touched = true;
        let frac = (t - self.t0) / self.per_px;
        self.per_px = (self.per_px / factor).clamp(1e-6, 1e15);
        self.t0 = t - frac * self.per_px;
    }

    /// Keyboard shortcuts. Skipped while a text field (the filter) has focus.
    fn shortcuts(&mut self, ui: &mut egui::Ui) {
        // Only a text field (filter, console) takes the keys; any other focused widget
        // must not, or one Tab would move focus there and end every shortcut.
        if ui.ctx().text_edit_focused() {
            return;
        }
        use egui::Key;
        // Shift+Tab first: egui's plain-Tab pattern also matches Shift+Tab, which
        // would otherwise be taken as a forward step.
        let (stab, tab) = ui.input_mut(|i| {
            let stab = i.consume_key(egui::Modifiers::SHIFT, Key::Tab);
            (stab, i.consume_key(egui::Modifiers::NONE, Key::Tab))
        });
        if tab || stab {
            // egui already read this Tab as "move focus": undo that.
            ui.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        let (pressed, shift) = ui.input(|i| {
            let plain = !i.modifiers.command && !i.modifiers.alt;
            let p = |k: Key| plain && i.key_pressed(k);
            (
                [
                    p(Key::F),
                    p(Key::Plus) || p(Key::Equals),
                    p(Key::Minus),
                    p(Key::Z),
                    p(Key::Home),
                    p(Key::End),
                    p(Key::R),
                    p(Key::D),
                    p(Key::Delete),
                    p(Key::Escape),
                    p(Key::N),
                ],
                i.modifiers.shift,
            )
        });
        let [fit, plus, minus, z, home, end, r, d, del, esc, n] = pressed;
        if n {
            self.repeat_search(!shift);
        }
        if tab {
            self.step_change(true, None);
        }
        if stab {
            self.step_change(false, None);
        }
        if r {
            self.step_change(!shift, Some(true));
        }
        if d {
            self.step_change(!shift, Some(false));
        }
        if fit {
            self.needs_fit = true;
        }
        let centre = self.t0 + self.view_w as f64 * self.per_px / 2.0;
        let at = self.cursor.map_or(centre, |c| c as f64);
        if plus || (z && !shift) {
            self.zoom_at(at, 2.0);
        }
        if minus || (z && shift) {
            self.zoom_at(at, 0.5);
        }
        if home || end {
            self.touched = true;
        }
        if home {
            self.t0 = self.wave.start as f64;
        }
        if end {
            self.t0 = self.wave.end as f64 - self.view_w as f64 * self.per_px;
        }
        if esc {
            (self.range_start, self.drag_row, self.drag_block) = (None, None, None);
            self.marker = None;
        }
        if del {
            if let Some(row) = self.sel_row.take().filter(|&r| r < self.view.rows.len()) {
                self.view.rows.remove(row);
                self.selected = None;
            }
        }
    }

    fn add(&mut self, idx: usize) {
        self.view.add(idx);
    }

    /// The window as a script: the rows, then the zoom and cursors.
    /// Where this design's window layout is remembered: one file per design (named from
    /// a hash of its signal paths, so the same design in a new dump finds it again).
    fn layout_path(&self) -> Option<std::path::PathBuf> {
        let dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config"))
            })?;
        let mut h: u64 = 0xcbf29ce484222325; // FNV-1a
        for s in &self.wave.signals {
            for b in s.path.bytes().chain(std::iter::once(b'\n')) {
                h = (h ^ b as u64).wrapping_mul(0x100000001b3);
            }
        }
        Some(
            dir.join("xezim-wave")
                .join("layouts")
                .join(format!("{h:016x}.do")),
        )
    }

    /// Start from the layout remembered for this design, if there is one.
    fn restore_layout(&mut self) {
        self.layout = self.layout_path();
        self.queue_layout();
    }

    fn queue_layout(&mut self) {
        if let Some(p) = self.layout.as_ref().filter(|p| p.exists()) {
            self.queue.push_back("wave clear".into());
            self.queue.push_back(format!("do {{{}}}", p.display()));
        }
    }

    fn save_layout(&self) {
        let Some(p) = self.layout.as_ref() else {
            return;
        };
        if self.view.rows.is_empty() {
            return; // do not overwrite a good layout with an empty window
        }
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, self.export_do(false));
    }

    /// The window as a script: the rows, then (`with_view`) the zoom and cursors.
    fn export_do(&self, with_view: bool) -> String {
        let mut out = String::from("# xezim-wave: load with `do <file>` or --script <file>\n");
        out += &self.view.export(&|i| self.wave.signals[i].path.clone());
        if !with_view {
            return out;
        }
        let (a, b) = (
            self.t0.max(0.0) as u64,
            (self.t0 + self.view_w as f64 * self.per_px).max(1.0) as u64,
        );
        if b > a {
            out += &format!(
                "wave zoom range {} {}\n",
                self.wave.time_label(a),
                self.wave.time_label(b)
            );
        }
        if let Some(c) = self.cursor {
            out += &format!("wave cursor {}\n", self.wave.time_label(c));
        }
        if let Some(m) = self.marker {
            out += &format!("wave marker {}\n", self.wave.time_label(m));
        }
        out
    }

    fn tree(
        &mut self,
        ui: &mut egui::Ui,
        scope: &Scope,
        depth: usize,
        to_add: &mut Vec<(usize, Option<String>)>,
    ) {
        let f = self.filter.to_lowercase();
        let body = |app: &mut App, ui: &mut egui::Ui, to_add: &mut Vec<(usize, Option<String>)>| {
            for c in &scope.children {
                app.tree(ui, c, depth + 1, to_add);
            }
            for &i in &scope.signals {
                let s = &app.wave.signals[i];
                if !f.is_empty() && !s.name.to_lowercase().contains(&f) {
                    continue;
                }
                let label = if s.width > 1 {
                    format!("{} [{}]", s.name, s.width)
                } else {
                    s.name.clone()
                };
                if ui.selectable_label(app.view.has(i), label).clicked() {
                    to_add.push((i, None));
                }
            }
        };
        if depth == 0 {
            body(self, ui, to_add);
        } else {
            let r = egui::CollapsingHeader::new(&scope.name)
                .default_open(depth < 2)
                .show(ui, |ui| body(self, ui, to_add));
            if r.header_response.double_clicked() {
                // add all of this scope's own signals, as a group named after the scope
                for &i in &scope.signals {
                    if f.is_empty() || self.wave.signals[i].name.to_lowercase().contains(&f) {
                        to_add.push((i, Some(scope.name.clone())));
                    }
                }
            }
        }
    }

    fn x_of(&self, t: f64, left: f32) -> f32 {
        left + ((t - self.t0) / self.per_px) as f32
    }

    fn draw_signal(&mut self, p: &egui::Painter, idx: usize, rect: Rect) {
        let (width, name) = (
            self.wave.signals[idx].width,
            self.wave.signals[idx].name.clone(),
        );
        let (t0, per_px, radix, end) = (self.t0, self.per_px, self.radix_of(idx), self.wave.end);
        let left = rect.left();
        let t_hi = t0 + per_px * rect.width() as f64;
        let ch = match self.wave.changes(idx) {
            Ok(c) => c,
            Err(e) => {
                p.text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    format!("{name}: {e}"),
                    FontId::proportional(12.0),
                    Color32::RED,
                );
                return;
            }
        };
        // First change at or before the left edge.
        let first = ch.partition_point(|c| (c.0 as f64) <= t0).saturating_sub(1);
        let (top, bot, mid) = (rect.top() + 4.0, rect.bottom() - 4.0, rect.center().y);
        let green = self
            .view
            .color
            .get(&idx)
            .map_or(Color32::from_rgb(90, 220, 110), |c| {
                Color32::from_rgb(c[0], c[1], c[2])
            });
        if width > 1 && self.view.analog.contains(&idx) {
            // A bus as a stepped line, scaled between its smallest and largest value.
            let e = self
                .analog_range
                .entry(idx)
                .or_insert((usize::MAX, 0.0, 0.0));
            if e.0 != ch.len() {
                let (mut lo, mut hi) = (f64::MAX, f64::MIN);
                for n in ch.iter().filter_map(|c| model::as_number(&c.1)) {
                    lo = lo.min(n);
                    hi = hi.max(n);
                }
                *e = if lo > hi {
                    (ch.len(), 0.0, 0.0)
                } else {
                    (ch.len(), lo, hi)
                };
            }
            let (lo, hi) = (e.1, e.2);
            let ypos = |n: f64| {
                if hi > lo {
                    bot - ((n - lo) / (hi - lo)) as f32 * (bot - top)
                } else {
                    mid
                }
            };
            let stroke = Stroke::new(1.3, green);
            let (mut prev_y, mut i) = (None::<f32>, first);
            while i < ch.len() && (ch[i].0 as f64) < t_hi {
                let x0 = (left + ((ch[i].0 as f64 - t0) / per_px) as f32).max(left);
                let te = ch.get(i + 1).map_or(end, |n| n.0);
                let x1 = (left + ((te as f64 - t0) / per_px) as f32).min(rect.right());
                if x1 - x0 < 1.0 {
                    // denser than a pixel: one vertical bar from the lowest to the highest value
                    let (mut ymin, mut ymax, mut j) = (f32::MAX, f32::MIN, i);
                    while j < ch.len()
                        && (ch[j].0 as f64) < t_hi
                        && (left + ((ch[j].0 as f64 - t0) / per_px) as f32) - x0 < 1.0
                    {
                        if let Some(n) = model::as_number(&ch[j].1) {
                            ymin = ymin.min(ypos(n));
                            ymax = ymax.max(ypos(n));
                        }
                        j += 1;
                    }
                    if ymin <= ymax {
                        p.line_segment([Pos2::new(x0, ymin), Pos2::new(x0, ymax)], stroke);
                    }
                    prev_y = None;
                    i = j.max(i + 1);
                    continue;
                }
                match model::as_number(&ch[i].1) {
                    Some(n) => {
                        let y = ypos(n);
                        if let Some(py) = prev_y {
                            p.line_segment([Pos2::new(x0, py), Pos2::new(x0, y)], stroke);
                        }
                        p.line_segment([Pos2::new(x0, y), Pos2::new(x1, y)], stroke);
                        prev_y = Some(y);
                    }
                    None => {
                        p.rect_filled(
                            Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x1, bot)),
                            0.0,
                            Color32::from_rgba_unmultiplied(230, 80, 80, 90),
                        );
                        prev_y = None;
                    }
                }
                i += 1;
            }
            if rect.height() >= 44.0 && hi > lo {
                let small = FontId::proportional(10.0);
                p.text(
                    Pos2::new(left + 3.0, top),
                    Align2::LEFT_TOP,
                    format!("{hi}"),
                    small.clone(),
                    Color32::GRAY,
                );
                p.text(
                    Pos2::new(left + 3.0, bot),
                    Align2::LEFT_BOTTOM,
                    format!("{lo}"),
                    small,
                    Color32::GRAY,
                );
            }
            return;
        }
        let mut i = first;
        while i < ch.len() && (ch[i].0 as f64) < t_hi {
            let (ts, v) = (&ch[i].0, &ch[i].1);
            let x0 = (left + ((*ts as f64 - t0) / per_px) as f32).max(left);
            let te = ch.get(i + 1).map_or(end, |n| n.0);
            let x1 = (left + ((te as f64 - t0) / per_px) as f32).min(rect.right());
            // Changes denser than a pixel: draw one solid block and skip them.
            if x1 - x0 < 1.0 {
                let mut j = i;
                while j + 1 < ch.len()
                    && (ch[j + 1].0 as f64) < t_hi
                    && (left + ((ch[j + 1].0 as f64 - t0) / per_px) as f32) - x0 < 1.0
                {
                    j += 1;
                }
                p.rect_filled(
                    Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x0 + 1.0, bot)),
                    0.0,
                    Color32::from_rgb(200, 160, 60),
                );
                i = j + 1;
                continue;
            }
            let unk = is_unknown(v);
            let col = if unk {
                Color32::from_rgb(230, 80, 80)
            } else {
                green
            };
            if width == 1 && !v.is_empty() {
                let y = match v[0] {
                    b'1' => top,
                    b'0' => bot,
                    _ => mid,
                };
                p.line_segment([Pos2::new(x0, y), Pos2::new(x1, y)], Stroke::new(1.5, col));
                if let Some(prev) = i.checked_sub(1).and_then(|k| ch.get(k)) {
                    let py = match prev.1.first() {
                        Some(b'1') => top,
                        Some(b'0') => bot,
                        _ => mid,
                    };
                    p.line_segment([Pos2::new(x0, py), Pos2::new(x0, y)], Stroke::new(1.5, col));
                }
            } else {
                let s = Stroke::new(1.2, col);
                let k = 3.0f32.min((x1 - x0) / 2.0);
                let pts = [
                    Pos2::new(x0, mid),
                    Pos2::new(x0 + k, top),
                    Pos2::new(x1 - k, top),
                    Pos2::new(x1, mid),
                    Pos2::new(x1 - k, bot),
                    Pos2::new(x0 + k, bot),
                    Pos2::new(x0, mid),
                ];
                p.add(egui::Shape::line(pts.to_vec(), s));
                let text = format_value(v, radix);
                if x1 - x0 > 8.0 * text.len() as f32 + 6.0 {
                    p.text(
                        Pos2::new((x0 + x1) / 2.0, mid),
                        Align2::CENTER_CENTER,
                        text,
                        FontId::monospace(12.0),
                        Color32::WHITE,
                    );
                }
            }
            i += 1;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

impl App {
    fn show(&mut self, ui: &mut egui::Ui) {
        // After the first frame's initial fit, so a script's zoom is not overridden.
        if !self.needs_fit {
            if let Some(f) = self.startup_do.take() {
                self.queue.push_back(format!("do {{{f}}}"));
            }
        }
        if let Some(c) = self.ctl.as_mut() {
            for m in c.poll() {
                let line = match m {
                    ctl::Msg::Paused(t) => format!("paused at {}", self.wave.time_label(t)),
                    ctl::Msg::Finished(t) => {
                        format!("simulation finished at {}", self.wave.time_label(t))
                    }
                    ctl::Msg::Other(l) => l,
                };
                self.log.push(line);
            }
            if c.state.is_running() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        self.pump();
        let live = self.running();
        if self.last_poll.elapsed().as_millis() >= 300 {
            self.last_poll = std::time::Instant::now();
            self.poll();
        }
        // Keep polling while a simulation runs; a finished file needs no timer.
        if live {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(300));
        }
        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Reload").clicked() {
                    self.reload();
                }
                if ui.button("Fit").clicked() {
                    self.needs_fit = true;
                }
                // Radix is per signal: these act on the selected one (also in its right-click menu).
                if let Some(sel) = self.selected {
                    let mut r = self.radix_of(sel);
                    ui.selectable_value(&mut r, Radix::Hex, "hex");
                    ui.selectable_value(&mut r, Radix::Bin, "bin");
                    ui.selectable_value(&mut r, Radix::Dec, "dec");
                    self.view.radix.insert(sel, r);
                } else {
                    ui.weak("select a signal to set its radix");
                }
                ui.checkbox(&mut self.follow, "Follow");
                if let Some(c) = &self.ctl {
                    let (txt, col) = match c.state {
                        ctl::State::Running => {
                            ("● running".to_string(), Color32::from_rgb(90, 220, 110))
                        }
                        ctl::State::Paused(t) => (
                            format!("paused @ {}", self.wave.time_label(t)),
                            Color32::from_rgb(230, 180, 60),
                        ),
                        ctl::State::Finished(t) => (
                            format!("finished @ {}", self.wave.time_label(t)),
                            Color32::GRAY,
                        ),
                    };
                    ui.colored_label(col, txt);
                } else if live {
                    ui.colored_label(Color32::from_rgb(90, 220, 110), "● running");
                }
                if ui.button("Clear").clicked() {
                    self.queue.push_back("wave clear".into());
                }
                if ui
                    .button("Save")
                    .on_hover_text("write the window to wave.do in the current folder")
                    .clicked()
                {
                    self.queue.push_back("write wave wave.do".into());
                }
                if ui
                    .button("Load")
                    .on_hover_text("replace the window with wave.do from the current folder")
                    .clicked()
                {
                    self.queue.push_back("wave clear".into());
                    self.queue.push_back("do wave.do".into());
                }
                ui.label(format!(
                    "{}  [{} .. {}]",
                    self.path,
                    self.wave.time_label(self.wave.start),
                    self.wave.time_label(self.wave.end)
                ));
                if let (Some(c), Some(m)) = (self.cursor, self.marker) {
                    ui.colored_label(
                        Color32::from_rgb(80, 200, 230),
                        format!("Δ {}", self.wave.time_label(c.abs_diff(m))),
                    );
                }
                if !self.err.is_empty() {
                    ui.colored_label(Color32::RED, &self.err);
                }
            });
        });
        egui::Panel::bottom("console")
            .resizable(true)
            .default_size(110.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .max_height(ui.available_height() - 26.0)
                    .show(ui, |ui| {
                        for l in &self.log {
                            ui.label(egui::RichText::new(l).monospace().size(12.0));
                        }
                    });
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.input)
                        .desired_width(f32::INFINITY)
                        .hint_text("xezim> type help")
                        .font(egui::TextStyle::Monospace),
                );
                if r.has_focus() {
                    // Up / Down walk the history
                    let (up, down) = ui.input(|i| {
                        (
                            i.key_pressed(egui::Key::ArrowUp),
                            i.key_pressed(egui::Key::ArrowDown),
                        )
                    });
                    if (up || down) && !self.history.is_empty() {
                        let n = self.history.len();
                        let p = match (self.hist_pos, up) {
                            (None, true) => n - 1,
                            (Some(p), true) => p.saturating_sub(1),
                            (Some(p), false) => (p + 1).min(n),
                            (None, false) => n,
                        };
                        self.hist_pos = Some(p);
                        self.input = self.history.get(p).cloned().unwrap_or_default();
                    }
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let line = std::mem::take(&mut self.input);
                    self.hist_pos = None;
                    if !line.trim().is_empty() {
                        self.log.push(format!("xezim> {line}"));
                        self.history.push(line.clone());
                        self.queue.push_back(line);
                    }
                    r.request_focus();
                }
            });
        egui::Panel::bottom("help").show(ui, |ui| {
            ui.weak("click: cursor · shift+click: marker (Δ) · Tab / Shift+Tab: next/prev change · r / Shift+R, d / Shift+D: next/prev rising/falling edge (1-bit) · f: fit · + / - or z / Shift+Z: zoom · Home/End · Del: remove · drag name: reorder · right-click name: radix, color, height, analog, name, group, divider · drag a name or group header: reorder · drag the ruler: zoom to range · n / Shift+N: next/prev search hit · click group: fold · Save/Load: wave.do · dbl-click scope: add as group");
        });
        egui::Panel::left("scopes")
            .default_size(240.0)
            .show(ui, |ui| {
                ui.text_edit_singleline(&mut self.filter);
                let mut to_add = vec![];
                egui::ScrollArea::both().show(ui, |ui| {
                    let root = std::mem::take(&mut self.wave.root);
                    self.tree(ui, &root, 0, &mut to_add);
                    self.wave.root = root;
                });
                for (i, group) in to_add {
                    self.add(i);
                    if group.is_some() {
                        self.view.set_group(i, group);
                    }
                }
            });
        egui::CentralPanel::default().show(ui, |ui| {
            let avail = ui.available_size();
            let (resp, painter) = ui.allocate_painter(avail, Sense::click_and_drag());
            let area = resp.rect;
            let name_w = 200.0;
            self.view_w = area.width() - name_w;
            if self.needs_fit {
                self.t0 = self.wave.start as f64;
                self.per_px =
                    (self.wave.end - self.wave.start).max(1) as f64 / self.view_w.max(100.0) as f64;
                self.needs_fit = false;
                self.touched = false;
            }
            let wave_rect = Rect::from_min_max(
                Pos2::new(area.left() + name_w, area.top() + RULER_H),
                area.max,
            );

            self.shortcuts(ui);
            // What is drawn, top to bottom: group headers, dividers and signals.
            let lines = self.view.lines();
            // Rows differ in height (a bus can be tall): `tops` are the lines' offsets.
            let heights: Vec<f32> = lines
                .iter()
                .map(|l| match l {
                    Line::Row(i) => match &self.view.rows[*i] {
                        Row::Sig(s) => self.view.height_of(*s) as f32,
                        Row::Div(_) => ROW_H,
                    },
                    Line::Header(_) => ROW_H,
                })
                .collect();
            let tops: Vec<f32> = heights
                .iter()
                .scan(0.0, |acc, h| {
                    let t = *acc;
                    *acc += h;
                    Some(t)
                })
                .collect();
            let total: f32 = heights.iter().sum();
            let line_index_at = |y: f32| -> Option<usize> {
                let r = y - wave_rect.top();
                (r >= 0.0 && r < total).then(|| tops.partition_point(|&t| t <= r) - 1)
            };
            let line_at = |y: f32| -> Option<Line> { line_index_at(y).map(|k| lines[k]) };
            let row_of = |l: Line| match l {
                Line::Header(i) | Line::Row(i) => i,
            };

            // Zoom around the pointer with ctrl+scroll / pinch, pan with drag or plain scroll.
            let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if let Some(m) = resp.hover_pos() {
                if zoom != 1.0 {
                    let tm = self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px;
                    self.per_px = (self.per_px / zoom as f64).clamp(1e-6, 1e15);
                    self.t0 = tm - (m.x - wave_rect.left()) as f64 * self.per_px;
                }
            }
            if resp.drag_started() {
                // On a row's name: reorder it. On a group header: move the group. On the
                // ruler: zoom to the range. Elsewhere: pan.
                (self.drag_row, self.drag_block, self.range_start) = (None, None, None);
                if let Some(m) = resp.interact_pointer_pos() {
                    if m.x < wave_rect.left() {
                        match line_at(m.y) {
                            Some(Line::Row(i)) => self.drag_row = Some(i),
                            Some(Line::Header(i)) => {
                                self.drag_block = Some(self.view.group_block(i))
                            }
                            None => {}
                        }
                    } else if m.y < wave_rect.top() {
                        self.range_start =
                            Some(self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px);
                    }
                }
            }
            let pan = if self.drag_row.is_none()
                && self.drag_block.is_none()
                && self.range_start.is_none()
            {
                resp.drag_delta().x
            } else {
                0.0
            };
            if pan != 0.0 || scroll.x != 0.0 || zoom != 1.0 {
                self.touched = true;
            }
            self.t0 -= (pan + scroll.x) as f64 * self.per_px;
            // The line under the pointer (clamped), as a drop target for a dragged row.
            let drop_line = ui.ctx().pointer_latest_pos().map(|m| {
                line_index_at(m.y).unwrap_or(if m.y < wave_rect.top() {
                    0
                } else {
                    lines.len().saturating_sub(1)
                })
            });
            if resp.drag_stopped() {
                let pos = resp
                    .interact_pointer_pos()
                    .or(ui.ctx().pointer_latest_pos());
                let below_all = pos.is_some_and(|m| m.y >= wave_rect.top() + total);
                let target = drop_line.and_then(|l| lines.get(l)).map(|l| row_of(*l));
                if let Some(block) = self.drag_block.take() {
                    let before = if below_all {
                        self.view.rows.len()
                    } else {
                        target.unwrap_or(0)
                    };
                    self.view.move_block(block, before);
                    self.sel_row = None;
                } else if let Some(from) = self.drag_row.take() {
                    let to = if below_all {
                        self.view.rows.len().saturating_sub(1)
                    } else {
                        target.unwrap_or(from)
                    };
                    self.view.move_row(from, to);
                    self.sel_row = None;
                } else if let (Some(a), Some(m)) = (self.range_start.take(), pos) {
                    let b = self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px;
                    if (b - a).abs() / self.per_px > 4.0 {
                        let (lo, hi) = (a.min(b), a.max(b));
                        self.t0 = lo;
                        self.per_px = (hi - lo) / self.view_w.max(100.0) as f64;
                        self.touched = true;
                    }
                }
            }
            if resp.clicked() {
                if let Some(m) = resp.interact_pointer_pos() {
                    let line = line_at(m.y);
                    if m.x < wave_rect.left() {
                        match line {
                            // a group header: fold or unfold the group
                            Some(Line::Header(i)) => {
                                if let Some(g) = self.view.group_of_row(i).map(String::from) {
                                    if !self.view.collapsed.remove(&g) {
                                        self.view.collapsed.insert(g);
                                    }
                                }
                            }
                            Some(Line::Row(i)) => self.select_row(i),
                            None => {}
                        }
                    } else {
                        // The row under the click becomes the selected one for Tab / r / d.
                        if let Some(Line::Row(i)) = line {
                            self.select_row(i);
                        }
                        let t = self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px;
                        if ui.input(|i| i.modifiers.shift) {
                            self.marker = Some(t.max(0.0) as u64);
                        } else {
                            self.cursor = Some(t.max(0.0) as u64);
                        }
                    }
                }
            }

            // Right-click a name: select the row and open its menu.
            if resp.secondary_clicked() {
                self.menu_row = None;
                if let Some(m) = resp
                    .interact_pointer_pos()
                    .filter(|m| m.x < wave_rect.left())
                {
                    if let Some(Line::Header(i)) = line_at(m.y) {
                        self.menu_row = Some(i);
                        self.menu_header = true;
                        self.edit_text = self.view.group_of_row(i).unwrap_or("").to_string();
                    }
                    if let Some(Line::Row(i)) = line_at(m.y) {
                        self.menu_header = false;
                        self.select_row(i);
                        self.menu_row = Some(i);
                        (self.edit_text, self.edit_group) = match &self.view.rows[i] {
                            Row::Sig(s) => (
                                self.view
                                    .alias
                                    .get(s)
                                    .cloned()
                                    .unwrap_or_else(|| self.wave.signals[*s].name.clone()),
                                self.view.group.get(s).cloned().unwrap_or_default(),
                            ),
                            Row::Div(l) => (l.clone(), String::new()),
                        };
                    }
                }
            }
            resp.context_menu(|ui| {
                // The menu sits over a narrow strip: without this its labels wrap per letter.
                ui.set_min_width(200.0);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                let Some(row) = self.menu_row.filter(|&r| r < self.view.rows.len()) else {
                    return ui.close();
                };
                let enter = |ui: &egui::Ui, r: &egui::Response| {
                    r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                };
                if self.menu_header {
                    let Some(g) = self.view.group_of_row(row).map(String::from) else {
                        return ui.close();
                    };
                    ui.horizontal(|ui| {
                        ui.label("Group");
                        let r = ui.text_edit_singleline(&mut self.edit_text);
                        if enter(ui, &r) && !self.edit_text.trim().is_empty() {
                            self.view.rename_group(&g, self.edit_text.trim());
                            ui.close();
                        }
                    });
                    if ui.button("Ungroup").clicked() {
                        self.view.ungroup(&g);
                        ui.close();
                    }
                    if ui.button("Remove group from window").clicked() {
                        self.view.remove_group(&g);
                        self.sel_row = None;
                        self.selected = None;
                        ui.close();
                    }
                    if ui.button("Fold all groups").clicked() {
                        self.view.collapsed = self.view.group.values().cloned().collect();
                        ui.close();
                    }
                    if ui.button("Unfold all groups").clicked() {
                        self.view.collapsed.clear();
                        ui.close();
                    }
                    return;
                }
                match self.view.rows[row].clone() {
                    Row::Sig(sel) => {
                        ui.horizontal(|ui| {
                            ui.label("Radix");
                            for (r, label) in [
                                (Radix::Hex, "hex"),
                                (Radix::Bin, "bin"),
                                (Radix::Dec, "dec"),
                            ] {
                                if ui
                                    .selectable_label(self.radix_of(sel) == r, label)
                                    .clicked()
                                {
                                    self.view.radix.insert(sel, r);
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Color");
                            for (_, c) in PALETTE {
                                let (rect, r) =
                                    ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                                ui.painter().rect_filled(
                                    rect,
                                    2.0,
                                    Color32::from_rgb(c[0], c[1], c[2]),
                                );
                                if r.clicked() {
                                    self.view.color.insert(sel, c);
                                }
                            }
                            if ui.small_button("auto").clicked() {
                                self.view.color.remove(&sel);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Height");
                            for (label, px) in [("1x", 24), ("2x", 48), ("4x", 96)] {
                                if ui
                                    .selectable_label(self.view.height_of(sel) == px, label)
                                    .clicked()
                                {
                                    self.view.set_height(sel, px);
                                }
                            }
                            if self.wave.signals[sel].width > 1 {
                                let mut on = self.view.analog.contains(&sel);
                                if ui.checkbox(&mut on, "analog").changed() {
                                    if on {
                                        self.view.analog.insert(sel);
                                        if self.view.height_of(sel) == view::ROW_PX {
                                            self.view.set_height(sel, 72); // a line needs some height
                                        }
                                    } else {
                                        self.view.analog.remove(&sel);
                                    }
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Name");
                            if ui.text_edit_singleline(&mut self.edit_text).changed() {
                                let t = self.edit_text.trim().to_string();
                                if t.is_empty() || t == self.wave.signals[sel].name {
                                    self.view.alias.remove(&sel);
                                } else {
                                    self.view.alias.insert(sel, t);
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Group");
                            let r = ui.text_edit_singleline(&mut self.edit_group);
                            if enter(ui, &r) {
                                self.view
                                    .set_group(sel, Some(self.edit_group.trim().to_string()));
                                self.sel_row =
                                    self.view.rows.iter().position(|r| *r == Row::Sig(sel));
                                ui.close();
                            }
                        });
                        if ui.button("Insert divider above").clicked() {
                            self.view.rows.insert(row, Row::Div(String::new()));
                            self.sel_row = None;
                            ui.close();
                        }
                        if ui.button("Remove from window").clicked() {
                            self.view.rows.remove(row);
                            self.sel_row = None;
                            self.selected = None;
                            ui.close();
                        }
                    }
                    Row::Div(_) => {
                        ui.horizontal(|ui| {
                            ui.label("Text");
                            if ui.text_edit_singleline(&mut self.edit_text).changed() {
                                self.view.rows[row] = Row::Div(self.edit_text.clone());
                            }
                        });
                        if ui.button("Remove divider").clicked() {
                            self.view.rows.remove(row);
                            self.sel_row = None;
                            ui.close();
                        }
                    }
                }
            });

            // Ruler: ~100px between ticks, rounded to 1/2/5 x 10^n.
            let raw = self.per_px * 100.0;
            let mag = 10f64.powf(raw.log10().floor());
            let step = [1.0, 2.0, 5.0, 10.0]
                .iter()
                .map(|m| m * mag)
                .find(|s| *s >= raw)
                .unwrap_or(raw);
            let mut t = (self.t0 / step).floor() * step;
            while self.x_of(t, wave_rect.left()) < area.right() {
                let x = self.x_of(t, wave_rect.left());
                if x >= wave_rect.left() {
                    painter.line_segment(
                        [
                            Pos2::new(x, area.top() + RULER_H - 6.0),
                            Pos2::new(x, area.bottom()),
                        ],
                        Stroke::new(1.0, Color32::from_gray(45)),
                    );
                    painter.text(
                        Pos2::new(x + 2.0, area.top() + 2.0),
                        Align2::LEFT_TOP,
                        self.wave.time_label(t.max(0.0) as u64),
                        FontId::proportional(11.0),
                        Color32::GRAY,
                    );
                }
                t += step;
            }

            if let Err(e) = self.wave.ensure(&self.view.sigs()) {
                self.err = e;
            } // one pass for all newly shown signals
            let wp = painter.with_clip_rect(wave_rect);
            let names_clip = |y: f32, h: f32| {
                Rect::from_min_size(Pos2::new(area.left(), y), Vec2::new(name_w - 4.0, h))
            };
            for (li, line) in lines.iter().enumerate() {
                let y = wave_rect.top() + tops[li];
                let h = heights[li];
                if y > area.bottom() {
                    break;
                }
                let full =
                    Rect::from_min_max(Pos2::new(area.left(), y), Pos2::new(area.right(), y + h));
                match *line {
                    Line::Header(i) => {
                        let g = self.view.group_of_row(i).unwrap_or("").to_string();
                        let closed = self.view.collapsed.contains(&g);
                        painter.rect_filled(
                            full,
                            0.0,
                            Color32::from_rgba_unmultiplied(120, 120, 160, 30),
                        );
                        let (cx, cy) = (area.left() + 10.0, y + ROW_H / 2.0);
                        let tri = if closed {
                            vec![
                                Pos2::new(cx - 3.0, cy - 5.0),
                                Pos2::new(cx - 3.0, cy + 5.0),
                                Pos2::new(cx + 4.0, cy),
                            ]
                        } else {
                            vec![
                                Pos2::new(cx - 5.0, cy - 3.0),
                                Pos2::new(cx + 5.0, cy - 3.0),
                                Pos2::new(cx, cy + 4.0),
                            ]
                        };
                        painter.add(egui::Shape::convex_polygon(
                            tri,
                            Color32::LIGHT_GRAY,
                            Stroke::NONE,
                        ));
                        painter.with_clip_rect(names_clip(y, h)).text(
                            Pos2::new(area.left() + 22.0, cy),
                            Align2::LEFT_CENTER,
                            g,
                            FontId::proportional(13.0),
                            Color32::WHITE,
                        );
                    }
                    Line::Row(i) => {
                        if self.sel_row == Some(i) {
                            painter.rect_filled(
                                full,
                                0.0,
                                Color32::from_rgba_unmultiplied(80, 120, 200, 70),
                            );
                        }
                        match self.view.rows[i].clone() {
                            Row::Div(label) => {
                                let cy = y + ROW_H / 2.0;
                                painter.line_segment(
                                    [Pos2::new(area.left(), cy), Pos2::new(area.right(), cy)],
                                    Stroke::new(1.0, Color32::from_gray(90)),
                                );
                                if !label.is_empty() {
                                    let galley = painter.layout_no_wrap(
                                        label,
                                        FontId::proportional(12.0),
                                        Color32::from_rgb(230, 180, 60),
                                    );
                                    let r = Rect::from_min_size(
                                        Pos2::new(area.left() + 6.0, cy - 8.0),
                                        galley.size() + Vec2::new(8.0, 0.0),
                                    );
                                    painter.rect_filled(r, 2.0, Color32::from_gray(28));
                                    painter.galley(
                                        Pos2::new(r.left() + 4.0, cy - galley.size().y / 2.0),
                                        galley,
                                        Color32::WHITE,
                                    );
                                }
                            }
                            Row::Sig(idx) => {
                                let r = Rect::from_min_size(
                                    Pos2::new(wave_rect.left(), y),
                                    Vec2::new(wave_rect.width(), h),
                                );
                                self.draw_signal(&wp, idx, r);
                                let name = self
                                    .view
                                    .alias
                                    .get(&idx)
                                    .cloned()
                                    .unwrap_or_else(|| self.wave.signals[idx].name.clone());
                                let radix = self.radix_of(idx);
                                let cur_val = self.cursor.and_then(|c| {
                                    let ch = self.wave.changes(idx).ok()?;
                                    let k = ch.partition_point(|x| x.0 <= c).checked_sub(1)?;
                                    Some(format_value(&ch[k].1, radix))
                                });
                                let label = match cur_val {
                                    Some(v) => format!("{name} = {v}"),
                                    None => name,
                                };
                                let indent = if self.view.group.contains_key(&idx) {
                                    14.0
                                } else {
                                    0.0
                                };
                                let col =
                                    self.view.color.get(&idx).map_or(Color32::LIGHT_GRAY, |c| {
                                        Color32::from_rgb(c[0], c[1], c[2])
                                    });
                                painter.with_clip_rect(names_clip(y, h)).text(
                                    Pos2::new(area.left() + 4.0 + indent, y + h / 2.0),
                                    Align2::LEFT_CENTER,
                                    label,
                                    FontId::monospace(12.0),
                                    col,
                                );
                            }
                        }
                    }
                }
            }
            if let Some(m) = self.marker {
                let x = self.x_of(m as f64, wave_rect.left());
                if x >= wave_rect.left() && x <= area.right() {
                    painter.line_segment(
                        [Pos2::new(x, area.top()), Pos2::new(x, area.bottom())],
                        Stroke::new(1.0, Color32::from_rgb(80, 200, 230)),
                    );
                }
            }
            if let (Some(from), Some(to)) = (self.drag_row, drop_line) {
                let from_line = lines
                    .iter()
                    .position(|l| *l == Line::Row(from))
                    .unwrap_or(to);
                let y = wave_rect.top()
                    + if to > from_line {
                        tops[to] + heights[to]
                    } else {
                        tops[to]
                    };
                painter.line_segment(
                    [Pos2::new(area.left(), y), Pos2::new(wave_rect.left(), y)],
                    Stroke::new(2.0, Color32::from_rgb(230, 180, 60)),
                );
            }
            if let (Some(a), Some(m)) = (self.range_start, ui.ctx().pointer_latest_pos()) {
                let (xa, xb) = (
                    self.x_of(a, wave_rect.left()),
                    m.x.clamp(wave_rect.left(), area.right()),
                );
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(xa.min(xb), area.top()),
                        Pos2::new(xa.max(xb), area.bottom()),
                    ),
                    0.0,
                    Color32::from_rgba_unmultiplied(80, 160, 255, 40),
                );
            }
            if let (Some(_), Some(to)) = (&self.drag_block, drop_line) {
                let below = ui
                    .ctx()
                    .pointer_latest_pos()
                    .is_some_and(|m| m.y >= wave_rect.top() + total);
                let y = wave_rect.top() + if below { total } else { tops[to] };
                painter.line_segment(
                    [Pos2::new(area.left(), y), Pos2::new(wave_rect.left(), y)],
                    Stroke::new(2.0, Color32::from_rgb(230, 180, 60)),
                );
            }
            if let Some(c) = self.cursor {
                let x = self.x_of(c as f64, wave_rect.left());
                if x >= wave_rect.left() && x <= area.right() {
                    painter.line_segment(
                        [Pos2::new(x, area.top()), Pos2::new(x, area.bottom())],
                        Stroke::new(1.0, Color32::YELLOW),
                    );
                    painter.text(
                        Pos2::new(x + 3.0, area.top() + 10.0),
                        Align2::LEFT_TOP,
                        self.wave.time_label(c),
                        FontId::proportional(11.0),
                        Color32::YELLOW,
                    );
                }
            }
        });
    }
}

fn locate_xezim() -> std::path::PathBuf {
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("xezim")));
    match sibling {
        Some(p) if p.exists() => p,
        _ => "xezim".into(),
    }
}

fn main() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `--script <file>`: a console script to run once the dump is open. (Not `-do`: xezim
    // takes that itself, and it goes on to xezim.)
    let interactive = args
        .iter()
        .position(|a| a == "-i" || a == "--interactive")
        .map(|i| args.remove(i))
        .is_some();
    let fresh = args
        .iter()
        .position(|a| a == "--no-layout")
        .map(|i| args.remove(i))
        .is_some();
    let startup_do = args
        .iter()
        .position(|a| a == "--script")
        .filter(|&i| i + 1 < args.len())
        .map(|i| {
            let f = args.remove(i + 1);
            args.remove(i);
            f
        });
    let Some(first) = args.first() else {
        return Err("usage: xezim-wave [--script f.do] dump.fst | xezim-wave [-i] [--script f.do] design.sv [xezim args...]".into());
    };
    let mut child = None;
    let mut ctl = None;
    let path = if first.ends_with(".fst") {
        first.clone()
    } else {
        let out = std::env::temp_dir().join(format!("xezim-wave-{}.fst", std::process::id()));
        // Short flush interval so the dump grows while the simulation runs.
        let sock = std::env::temp_dir().join(format!("xezim-wave-{}.sock", std::process::id()));
        let mut cmd = std::process::Command::new(locate_xezim());
        cmd.env("XEZIM_FST_FLUSH_SECS", "0.25")
            .arg("--fst")
            .arg(&out);
        if interactive {
            cmd.arg("--control").arg(&sock);
        }
        let ch = cmd
            .args(&args)
            .spawn()
            .map_err(|e| format!("cannot run xezim: {e}"))?;
        child = Some(ch);
        if interactive {
            // the simulation waits for us before time 0
            let t = std::time::Instant::now();
            ctl = loop {
                match ctl::Ctl::connect(&sock.to_string_lossy()) {
                    Ok(c) => break Some(c),
                    Err(e) => {
                        if let Ok(Some(st)) = child.as_mut().unwrap().try_wait() {
                            return Err(format!(
                                "xezim exited with {st} before accepting the control connection"
                            ));
                        }
                        if t.elapsed().as_secs() > 120 {
                            return Err(format!("cannot connect to the simulation: {e}"));
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
            };
        }
        // The header lands as soon as the dump opens; wait for a readable file.
        let t = std::time::Instant::now();
        while Wave::open(&out.to_string_lossy()).is_err() {
            if let Ok(Some(st)) = child.as_mut().unwrap().try_wait() {
                return Err(format!("xezim exited with {st} before writing a dump"));
            }
            if t.elapsed().as_secs() > 60 {
                return Err("timed out waiting for the dump".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        out.to_string_lossy().into_owned()
    };
    let mut app = App::new(path, child)?;
    app.startup_do = startup_do;
    if !fresh {
        app.restore_layout();
    }
    app.ctl = ctl;
    eframe::run_native(
        "xezim-wave",
        eframe::NativeOptions::default(),
        Box::new(|_| Ok(Box::new(app))),
    )
    .map_err(|e| e.to_string())
}

impl Drop for App {
    fn drop(&mut self) {
        self.save_layout();
        if let Some(c) = &mut self.child {
            let _ = c.kill(); // closing the window ends the simulation it started
            let _ = c.wait();
            let _ = std::fs::remove_file(&self.path); // and its temporary dump
        }
    }
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    use eframe::egui::{Event, Key, Modifiers, RawInput};

    fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(raw, |ui| app.show(ui));
    }

    fn key(k: Key, shift: bool) -> Vec<Event> {
        let modifiers = if shift {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        [true, false]
            .map(|pressed| Event::Key {
                key: k,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
            .to_vec()
    }

    /// Tab / Shift+Tab step through the selected signal's changes, press after press.
    /// (egui reads Tab as "move focus"; the first version stopped after one press.)
    /// Set XEZIM_WAVE_TEST_FST to a dump with `cnt` (changes at 0, 5, 15, 25, ...).
    #[test]
    fn tab_and_shift_tab_step_through_changes() {
        let Ok(p) = std::env::var("XEZIM_WAVE_TEST_FST") else {
            return;
        };
        let mut app = App::new(p, None).unwrap();
        let cnt = app
            .wave
            .signals
            .iter()
            .position(|s| s.name == "cnt")
            .unwrap();
        app.selected = Some(cnt);
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        } // layout, initial fit
        app.cursor = Some(0);
        let mut seen = vec![];
        for _ in 0..4 {
            frame(&ctx, &mut app, key(Key::Tab, false));
            frame(&ctx, &mut app, vec![]);
            seen.push(app.cursor.unwrap());
        }
        assert_eq!(
            seen,
            vec![5, 15, 25, 35],
            "Tab moves to the next change every time"
        );
        for want in [25, 15, 5] {
            frame(&ctx, &mut app, key(Key::Tab, true));
            frame(&ctx, &mut app, vec![]);
            assert_eq!(app.cursor, Some(want), "Shift+Tab goes back");
        }
    }

    /// The right-click radix menu must be wide enough to read (its labels once
    /// wrapped one letter per line).
    #[test]
    fn radix_menu_is_not_squeezed() {
        let Ok(p) = std::env::var("XEZIM_WAVE_TEST_FST") else {
            return;
        };
        let mut app = App::new(p, None).unwrap();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        // A secondary click on the first signal's name (names column, first row).
        let pos = Pos2::new(380.0, 62.0);
        let btn = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![Event::PointerMoved(pos)]);
        frame(&ctx, &mut app, vec![btn(true)]);
        frame(&ctx, &mut app, vec![btn(false)]);
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(
            app.menu_row.is_some() && app.selected.is_some(),
            "the click did not land on a signal name"
        );
        let widest = ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|l| l.order == egui::Order::Foreground)
                .filter_map(|l| m.area_rect(l.id))
                .map(|r| r.width())
                .fold(0.0f32, f32::max)
        });
        assert!(widest >= 100.0, "menu popup is only {widest}px wide");
    }

    /// A window exported with `write wave` and read back with `do` is the same window:
    /// rows, dividers, colours, names, groups and radix.
    #[test]
    fn wave_do_export_import_round_trip() {
        let Ok(p) = std::env::var("XEZIM_WAVE_TEST_FST") else {
            return;
        };
        let mut a = App::new(p.clone(), None).unwrap();
        for l in [
            "wave clear",
            "add wave -group {Bus A} -color red -label {the counter} -radix bin /t/cnt",
            "add wave -divider {clock section}",
            "add wave -color #55aaff /t/clk",
        ] {
            a.exec(l);
        }
        assert!(a.log.iter().all(|l| !l.starts_with("error")), "{:?}", a.log);
        let text = a.export_do(true);
        let mut b = App::new(p, None).unwrap();
        b.exec("wave clear");
        for l in text.lines() {
            b.exec(l);
        }
        assert!(
            b.log.iter().all(|l| !l.starts_with("error")),
            "{:?}\n{text}",
            b.log
        );
        assert_eq!(a.view.rows, b.view.rows, "{text}");
        assert_eq!(a.view.color, b.view.color);
        assert_eq!(a.view.alias, b.view.alias);
        assert_eq!(a.view.group, b.view.group);
        assert_eq!(a.view.radix.len(), b.view.radix.len());
        assert_eq!(a.view.rows.len(), 3);
    }

    fn with_dump() -> Option<App> {
        App::new(std::env::var("XEZIM_WAVE_TEST_FST").ok()?, None).ok()
    }

    #[test]
    fn search_finds_values_forward_and_back() {
        let Some(mut app) = with_dump() else { return };
        app.exec("search /t/cnt 3"); // hex 3: counts 1, 2, 3 at 5, 15, 25 ns
        assert_eq!(app.cursor, Some(25), "{:?}", app.log);
        app.exec("search /t/cnt d3");
        assert_eq!(app.cursor, Some(25));
        app.repeat_search(true); // n: it never has that value again
        assert!(
            app.log.last().unwrap().contains("no later"),
            "{:?}",
            app.log
        );
        app.exec("search -prev /t/cnt 1");
        assert_eq!(app.cursor, Some(5));
        app.exec("search /t/cnt 1ff");
        assert!(
            app.log.last().unwrap().starts_with("error"),
            "does not fit in 8 bits"
        );
        app.exec("search /t/* 1");
        assert!(
            app.log.last().unwrap().starts_with("error"),
            "more than one signal"
        );
    }

    #[test]
    fn analog_and_height_draw_and_survive_a_round_trip() {
        let Some(mut app) = with_dump() else { return };
        for l in [
            "wave clear",
            "add wave -format analog-step -height 96 /t/cnt",
            "add wave /t/clk",
        ] {
            app.exec(l);
        }
        let cnt = app
            .wave
            .signals
            .iter()
            .position(|s| s.name == "cnt")
            .unwrap();
        assert!(app.view.analog.contains(&cnt) && app.view.height_of(cnt) == 96);
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]); // draws the analog trace and the tall row
        }
        assert!(app.err.is_empty(), "{}", app.err);
        let text = app.export_do(false);
        assert!(
            text.contains("-format analog-step") && text.contains("-height 96"),
            "{text}"
        );
        app.exec("wave analog /t/cnt off");
        app.exec("wave height /t/cnt 24");
        assert!(!app.view.analog.contains(&cnt) && app.view.height_of(cnt) == 24);
    }

    #[test]
    fn the_layout_comes_back_in_a_new_session() {
        let Ok(p) = std::env::var("XEZIM_WAVE_TEST_FST") else {
            return;
        };
        let file =
            std::env::temp_dir().join(format!("xezim_wave_layout_{}.do", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut a = App::new(p.clone(), None).unwrap();
        for l in [
            "wave clear",
            "add wave -group G -color orange -label cnt2 /t/cnt",
            "add wave -divider {d}",
            "add wave /t/clk",
        ] {
            a.exec(l);
        }
        a.layout = Some(file.clone());
        a.save_layout();
        let mut b = App::new(p, None).unwrap();
        b.layout = Some(file.clone());
        b.queue_layout();
        b.pump();
        assert!(b.log.iter().all(|l| !l.starts_with("error")), "{:?}", b.log);
        assert_eq!(a.view.rows, b.view.rows);
        assert_eq!(a.view.group, b.view.group);
        assert_eq!(a.view.color, b.view.color);
        assert_eq!(a.view.alias, b.view.alias);
        let _ = std::fs::remove_file(&file);
        // An empty window must not overwrite a good layout.
        a.view.rows.clear();
        a.layout = Some(file.clone());
        a.save_layout();
        assert!(!file.exists());
    }

    #[test]
    fn dragging_on_the_ruler_zooms_to_the_range() {
        let Some(mut app) = with_dump() else { return };
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let (before, left) = (app.per_px, 450.0); // the waveform starts a little right of 450
        let ruler_y = 40.0;
        let at = |x: f32| Pos2::new(left + x, ruler_y);
        let btn = |x: f32, pressed| Event::PointerButton {
            pos: at(x),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![Event::PointerMoved(at(60.0))]);
        frame(&ctx, &mut app, vec![btn(60.0, true)]);
        frame(&ctx, &mut app, vec![Event::PointerMoved(at(120.0))]);
        frame(&ctx, &mut app, vec![Event::PointerMoved(at(180.0))]);
        frame(&ctx, &mut app, vec![btn(180.0, false)]);
        frame(&ctx, &mut app, vec![]);
        assert!(
            app.per_px < before / 2.0,
            "zoomed in: {} -> {}",
            before,
            app.per_px
        );
        assert!(app.touched);
    }
}
