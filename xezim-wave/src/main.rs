//! xezim-wave: native viewer for FST dumps.
//!   xezim-wave dump.fst              open a dump
//!   xezim-wave design.sv [args...]   run `xezim --fst <tmp> design.sv args...`, then open it
mod cmd;
mod ctl;
mod model;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use model::{Radix, Scope, Wave, format_value, is_unknown};

const ROW_H: f32 = 24.0;
const RULER_H: f32 = 22.0;

struct App {
    wave: Wave,
    path: String,
    shown: Vec<usize>, // signal indexes, in display order
    t0: f64,           // left edge of the view, in time units
    per_px: f64,       // time units per pixel
    cursor: Option<u64>,
    queue: std::collections::VecDeque<String>, // console lines waiting to run (a script, or typed while running)
    ctl: Option<ctl::Ctl>,                     // run control of the simulation, with -i
    log: Vec<String>,                          // console output
    input: String,                             // console input line
    history: Vec<String>,
    hist_pos: Option<usize>,
    startup_do: Option<String>, // -do <file>, run on the first frame
    marker: Option<u64>,        // second cursor (shift+click); the toolbar shows the delta
    drag_row: Option<usize>,    // row being dragged to reorder
    selected: Option<usize>,    // signal index; Tab / Shift+Tab step through its changes
    radix: std::collections::HashMap<usize, Radix>, // per signal; absent = hex
    menu_on_names: bool,        // the last right-click was on a signal name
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
            shown: first,
            cursor: None,
            queue: Default::default(),
            ctl: None,
            log: vec![],
            input: String::new(),
            history: vec![],
            hist_pos: None,
            startup_do: None,
            marker: None,
            drag_row: None,
            selected: None,
            radix: Default::default(),
            menu_on_names: false,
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
                let names: Vec<String> = self
                    .shown
                    .iter()
                    .map(|&i| self.wave.signals[i].path.clone())
                    .collect();
                let radix: Vec<(String, Radix)> = self
                    .radix
                    .iter()
                    .map(|(&i, &r)| (self.wave.signals[i].path.clone(), r))
                    .collect();
                let sel = self.selected.map(|i| self.wave.signals[i].path.clone());
                let find = |n: &String| w.signals.iter().position(|s| &s.path == n);
                self.shown = names.iter().filter_map(find).collect();
                self.radix = radix
                    .iter()
                    .filter_map(|(n, r)| find(n).map(|i| (i, *r)))
                    .collect();
                self.selected = sel.as_ref().and_then(find);
                self.wave = w;
                self.err.clear();
            }
            Err(e) => self.err = e,
        }
    }

    fn radix_of(&self, idx: usize) -> Radix {
        self.radix.get(&idx).copied().unwrap_or(Radix::Hex)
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
        let Some(idx) = self.selected.or(self.shown.first().copied()) else {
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
                Cmd::AddWave { pat, radix } => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    for &i in &m {
                        self.add(i);
                        if let Some(r) = radix {
                            self.radix.insert(i, r);
                        }
                    }
                    self.log.push(format!("{} signal(s) added", m.len()));
                }
                Cmd::DeleteWave(pat) => {
                    let m = self.matching(&pat);
                    self.shown.retain(|i| !m.contains(i));
                    if self.selected.is_some_and(|s| m.contains(&s)) {
                        self.selected = None;
                    }
                }
                Cmd::SetRadix { pat, radix } => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    for i in m {
                        self.radix.insert(i, radix);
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
                ],
                i.modifiers.shift,
            )
        });
        let [fit, plus, minus, z, home, end, r, d, del, esc] = pressed;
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
            self.marker = None;
        }
        if del {
            if let Some(sel) = self.selected.take() {
                self.shown.retain(|&i| i != sel);
            }
        }
    }

    fn add(&mut self, idx: usize) {
        if !self.shown.contains(&idx) {
            self.shown.push(idx);
        }
    }

    fn tree(&mut self, ui: &mut egui::Ui, scope: &Scope, depth: usize, to_add: &mut Vec<usize>) {
        let f = self.filter.to_lowercase();
        let body = |app: &mut App, ui: &mut egui::Ui, to_add: &mut Vec<usize>| {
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
                if ui.selectable_label(app.shown.contains(&i), label).clicked() {
                    to_add.push(i);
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
                // add all of this scope's own signals
                for &i in &scope.signals {
                    if f.is_empty() || self.wave.signals[i].name.to_lowercase().contains(&f) {
                        to_add.push(i);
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
        let green = Color32::from_rgb(90, 220, 110);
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
                    self.radix.insert(sel, r);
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
                    self.shown.clear();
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
            ui.weak("click: cursor · shift+click: marker (Δ) · Tab / Shift+Tab: next/prev change · r / Shift+R, d / Shift+D: next/prev rising/falling edge (1-bit) · f: fit · + / - or z / Shift+Z: zoom · Home/End · Del: remove · drag name: reorder · right-click name: radix · dbl-click scope: add all");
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
                for i in to_add {
                    self.add(i);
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

            // Zoom around the pointer with ctrl+scroll / pinch, pan with drag or plain scroll.
            self.shortcuts(ui);
            let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if let Some(m) = resp.hover_pos() {
                if zoom != 1.0 {
                    let tm = self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px;
                    self.per_px = (self.per_px / zoom as f64).clamp(1e-6, 1e15);
                    self.t0 = tm - (m.x - wave_rect.left()) as f64 * self.per_px;
                }
            }
            if resp.drag_started() {
                // a drag that starts on a signal name reorders, elsewhere it pans
                self.drag_row = resp
                    .interact_pointer_pos()
                    .filter(|m| m.x < wave_rect.left())
                    .and_then(|m| {
                        let row = ((m.y - wave_rect.top()) / ROW_H).floor();
                        (row >= 0.0 && (row as usize) < self.shown.len()).then_some(row as usize)
                    });
            }
            let pan = if self.drag_row.is_none() {
                resp.drag_delta().x
            } else {
                0.0
            };
            if pan != 0.0 || scroll.x != 0.0 || zoom != 1.0 {
                self.touched = true;
            }
            self.t0 -= (pan + scroll.x) as f64 * self.per_px;
            let drop_row = ui.ctx().pointer_latest_pos().map(|m| {
                (((m.y - wave_rect.top()) / ROW_H).floor().max(0.0) as usize)
                    .min(self.shown.len().saturating_sub(1))
            });
            if resp.drag_stopped() {
                if let (Some(from), Some(to)) = (self.drag_row.take(), drop_row) {
                    if from >= self.shown.len() {
                        return;
                    }
                    let item = self.shown.remove(from);
                    self.shown.insert(to, item);
                }
            }
            if resp.clicked() || resp.dragged() {
                if let Some(m) = resp.interact_pointer_pos() {
                    if m.x < wave_rect.left() && resp.clicked() {
                        // click a name: select that signal
                        let row = ((m.y - wave_rect.top()) / ROW_H).floor();
                        if row >= 0.0 {
                            self.selected = self.shown.get(row as usize).copied();
                        }
                    }
                    if m.x > wave_rect.left() && resp.clicked() {
                        // The row under the click becomes the selected signal for Tab / r / d.
                        let row = ((m.y - wave_rect.top()) / ROW_H).floor();
                        if row >= 0.0 && (row as usize) < self.shown.len() {
                            self.selected = Some(self.shown[row as usize]);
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

            // Right-click a signal name: select it and offer a radix menu.
            if resp.secondary_clicked() {
                self.menu_on_names = false;
                if let Some(m) = resp.interact_pointer_pos() {
                    if m.x < wave_rect.left() {
                        let row = ((m.y - wave_rect.top()) / ROW_H).floor();
                        if row >= 0.0 {
                            if let Some(&i) = self.shown.get(row as usize) {
                                self.selected = Some(i);
                                self.menu_on_names = true;
                            }
                        }
                    }
                }
            }
            resp.context_menu(|ui| {
                // The menu sits over a narrow strip: without this its labels wrap per letter.
                ui.set_min_width(130.0);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                match self.selected.filter(|_| self.menu_on_names) {
                    Some(sel) => {
                        for (r, label) in [
                            (Radix::Hex, "Hexadecimal"),
                            (Radix::Bin, "Binary"),
                            (Radix::Dec, "Decimal"),
                        ] {
                            if ui
                                .selectable_label(self.radix_of(sel) == r, label)
                                .clicked()
                            {
                                self.radix.insert(sel, r);
                                ui.close();
                            }
                        }
                    }
                    None => ui.close(),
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

            let shown = self.shown.clone();
            if let Err(e) = self.wave.ensure(&shown) {
                self.err = e;
            } // one pass for all newly shown signals
            let wp = painter.with_clip_rect(wave_rect);
            for (row, &idx) in shown.iter().enumerate() {
                let y = wave_rect.top() + row as f32 * ROW_H;
                let r = Rect::from_min_size(
                    Pos2::new(wave_rect.left(), y),
                    Vec2::new(wave_rect.width(), ROW_H),
                );
                if r.top() > area.bottom() {
                    break;
                }
                if self.selected == Some(idx) {
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(area.left(), y),
                            Pos2::new(area.right(), y + ROW_H),
                        ),
                        0.0,
                        Color32::from_rgba_unmultiplied(80, 120, 200, 70),
                    );
                }
                self.draw_signal(&wp, idx, r);
                let name = self.wave.signals[idx].name.clone();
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
                painter
                    .with_clip_rect(Rect::from_min_size(
                        Pos2::new(area.left(), y),
                        Vec2::new(name_w - 4.0, ROW_H),
                    ))
                    .text(
                        Pos2::new(area.left() + 4.0, y + ROW_H / 2.0),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::monospace(12.0),
                        Color32::LIGHT_GRAY,
                    );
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
            if let (Some(from), Some(to)) = (self.drag_row, drop_row) {
                let y = wave_rect.top() + if to > from { to + 1 } else { to } as f32 * ROW_H;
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
    // `-do <file>`: a console script to run once the dump is open.
    let interactive = args
        .iter()
        .position(|a| a == "-i" || a == "--interactive")
        .map(|i| args.remove(i))
        .is_some();
    let startup_do = args
        .iter()
        .position(|a| a == "-do")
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
            app.menu_on_names && app.selected.is_some(),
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
}
