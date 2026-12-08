//! xezim-wave: native viewer for FST dumps.
//!   xezim-wave dump.fst              open a dump
//!   xezim-wave design.sv [args...]   run `xezim --fst <tmp> design.sv args...`, then open it
mod model;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use model::{Radix, Scope, Wave, format_value, is_unknown};

const ROW_H: f32 = 24.0;
const RULER_H: f32 = 22.0;

struct App {
    wave: Wave,
    path: String,
    shown: Vec<usize>,     // signal indexes, in display order
    t0: f64,               // left edge of the view, in time units
    per_px: f64,           // time units per pixel
    cursor: Option<u64>,
    radix: Radix,
    filter: String,
    err: String,
    child: Option<std::process::Child>, // the simulation, when we started it
    follow: bool,
    view_w: f32,
    needs_fit: bool, // fit to the real window width on the first frame
    last_poll: std::time::Instant,
}

impl App {
    fn new(path: String, child: Option<std::process::Child>) -> Result<App, String> {
        let wave = Wave::open(&path)?;
        let span = (wave.end - wave.start).max(1) as f64;
        let first: Vec<usize> = (0..wave.signals.len().min(32)).collect(); // start with something to look at
        Ok(App { t0: wave.start as f64, per_px: span / 900.0, wave, path, shown: first, cursor: None, radix: Radix::Hex, filter: String::new(), err: String::new(), follow: child.is_some(), child, view_w: 900.0, needs_fit: true, last_poll: std::time::Instant::now() })
    }

    fn reload(&mut self) {
        match Wave::open(&self.path) {
            Ok(w) => {
                let names: Vec<String> = self.shown.iter().map(|&i| self.wave.signals[i].path.clone()).collect();
                self.shown = names.iter().filter_map(|n| w.signals.iter().position(|s| &s.path == n)).collect();
                self.wave = w;
                self.err.clear();
            }
            Err(e) => self.err = e,
        }
    }

    fn running(&mut self) -> bool {
        self.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }

    /// Live update: when the dump file grew, pull in the new changes.
    fn poll(&mut self) {
        if self.wave.file_changed() {
            match self.wave.refresh() {
                Ok(()) => self.err.clear(),
                Err(e) => self.err = e, // a half-written moment: retried on the next poll
            }
            if self.follow {
                let w = self.view_w as f64 * self.per_px;
                self.t0 = (self.wave.end as f64 - w * 0.95).max(self.wave.start as f64);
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
                let label = if s.width > 1 { format!("{} [{}]", s.name, s.width) } else { s.name.clone() };
                if ui.selectable_label(app.shown.contains(&i), label).clicked() {
                    to_add.push(i);
                }
            }
        };
        if depth == 0 {
            body(self, ui, to_add);
        } else {
            egui::CollapsingHeader::new(&scope.name).default_open(depth < 2).show(ui, |ui| body(self, ui, to_add));
        }
    }

    fn x_of(&self, t: f64, left: f32) -> f32 {
        left + ((t - self.t0) / self.per_px) as f32
    }

    fn draw_signal(&mut self, p: &egui::Painter, idx: usize, rect: Rect) {
        let (width, name) = (self.wave.signals[idx].width, self.wave.signals[idx].name.clone());
        let (t0, per_px, radix, end) = (self.t0, self.per_px, self.radix, self.wave.end);
        let left = rect.left();
        let t_hi = t0 + per_px * rect.width() as f64;
        let ch = match self.wave.changes(idx) {
            Ok(c) => c,
            Err(e) => {
                p.text(rect.left_center(), Align2::LEFT_CENTER, format!("{name}: {e}"), FontId::proportional(12.0), Color32::RED);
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
                while j + 1 < ch.len() && (ch[j + 1].0 as f64) < t_hi && (left + ((ch[j + 1].0 as f64 - t0) / per_px) as f32) - x0 < 1.0 {
                    j += 1;
                }
                p.rect_filled(Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x0 + 1.0, bot)), 0.0, Color32::from_rgb(200, 160, 60));
                i = j + 1;
                continue;
            }
            let unk = is_unknown(v);
            let col = if unk { Color32::from_rgb(230, 80, 80) } else { green };
            if width == 1 && !v.is_empty() {
                let y = match v[0] { b'1' => top, b'0' => bot, _ => mid };
                p.line_segment([Pos2::new(x0, y), Pos2::new(x1, y)], Stroke::new(1.5, col));
                if let Some(prev) = i.checked_sub(1).and_then(|k| ch.get(k)) {
                    let py = match prev.1.first() { Some(b'1') => top, Some(b'0') => bot, _ => mid };
                    p.line_segment([Pos2::new(x0, py), Pos2::new(x0, y)], Stroke::new(1.5, col));
                }
            } else {
                let s = Stroke::new(1.2, col);
                let k = 3.0f32.min((x1 - x0) / 2.0);
                let pts = [Pos2::new(x0, mid), Pos2::new(x0 + k, top), Pos2::new(x1 - k, top), Pos2::new(x1, mid), Pos2::new(x1 - k, bot), Pos2::new(x0 + k, bot), Pos2::new(x0, mid)];
                p.add(egui::Shape::line(pts.to_vec(), s));
                let text = format_value(v, radix);
                if x1 - x0 > 8.0 * text.len() as f32 + 6.0 {
                    p.text(Pos2::new((x0 + x1) / 2.0, mid), Align2::CENTER_CENTER, text, FontId::monospace(12.0), Color32::WHITE);
                }
            }
            i += 1;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let live = self.running();
        if self.last_poll.elapsed().as_millis() >= 300 {
            self.last_poll = std::time::Instant::now();
            self.poll();
        }
        // Keep polling while a simulation runs; a finished file needs no timer.
        if live { ui.ctx().request_repaint_after(std::time::Duration::from_millis(300)); }
        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Reload").clicked() { self.reload(); }
                if ui.button("Fit").clicked() { self.needs_fit = true; }
                ui.selectable_value(&mut self.radix, Radix::Hex, "hex");
                ui.selectable_value(&mut self.radix, Radix::Bin, "bin");
                ui.selectable_value(&mut self.radix, Radix::Dec, "dec");
                ui.checkbox(&mut self.follow, "Follow");
                if live { ui.colored_label(Color32::from_rgb(90, 220, 110), "● running"); }
                if ui.button("Clear").clicked() { self.shown.clear(); }
                ui.label(format!("{}  [{} .. {}]", self.path, self.wave.time_label(self.wave.start), self.wave.time_label(self.wave.end)));
                if !self.err.is_empty() { ui.colored_label(Color32::RED, &self.err); }
            });
        });
        egui::Panel::left("scopes").default_size(240.0).show(ui, |ui| {
            ui.text_edit_singleline(&mut self.filter);
            let mut to_add = vec![];
            egui::ScrollArea::both().show(ui, |ui| {
                let root = std::mem::take(&mut self.wave.root);
                self.tree(ui, &root, 0, &mut to_add);
                self.wave.root = root;
            });
            for i in to_add { self.add(i); }
        });
        egui::CentralPanel::default().show(ui, |ui| {
            let avail = ui.available_size();
            let (resp, painter) = ui.allocate_painter(avail, Sense::click_and_drag());
            let area = resp.rect;
            let name_w = 200.0;
            self.view_w = area.width() - name_w;
            if self.needs_fit {
                self.t0 = self.wave.start as f64;
                self.per_px = (self.wave.end - self.wave.start).max(1) as f64 / self.view_w.max(100.0) as f64;
                self.needs_fit = false;
            }
            let wave_rect = Rect::from_min_max(Pos2::new(area.left() + name_w, area.top() + RULER_H), area.max);

            // Zoom around the pointer with ctrl+scroll / pinch, pan with drag or plain scroll.
            let (zoom, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if let Some(m) = resp.hover_pos() {
                if zoom != 1.0 {
                    let tm = self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px;
                    self.per_px = (self.per_px / zoom as f64).clamp(1e-6, 1e15);
                    self.t0 = tm - (m.x - wave_rect.left()) as f64 * self.per_px;
                }
            }
            self.t0 -= (resp.drag_delta().x + scroll.x) as f64 * self.per_px;
            if resp.clicked() || resp.dragged() {
                if let Some(m) = resp.interact_pointer_pos() {
                    if m.x > wave_rect.left() && resp.clicked() {
                        let t = self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px;
                        self.cursor = Some(t.max(0.0) as u64);
                    }
                }
            }

            // Ruler: ~100px between ticks, rounded to 1/2/5 x 10^n.
            let raw = self.per_px * 100.0;
            let mag = 10f64.powf(raw.log10().floor());
            let step = [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(raw);
            let mut t = (self.t0 / step).floor() * step;
            while self.x_of(t, wave_rect.left()) < area.right() {
                let x = self.x_of(t, wave_rect.left());
                if x >= wave_rect.left() {
                    painter.line_segment([Pos2::new(x, area.top() + RULER_H - 6.0), Pos2::new(x, area.bottom())], Stroke::new(1.0, Color32::from_gray(45)));
                    painter.text(Pos2::new(x + 2.0, area.top() + 2.0), Align2::LEFT_TOP, self.wave.time_label(t.max(0.0) as u64), FontId::proportional(11.0), Color32::GRAY);
                }
                t += step;
            }

            let shown = self.shown.clone();
            let wp = painter.with_clip_rect(wave_rect);
            for (row, &idx) in shown.iter().enumerate() {
                let y = wave_rect.top() + row as f32 * ROW_H;
                let r = Rect::from_min_size(Pos2::new(wave_rect.left(), y), Vec2::new(wave_rect.width(), ROW_H));
                if r.top() > area.bottom() { break; }
                self.draw_signal(&wp, idx, r);
                let name = self.wave.signals[idx].name.clone();
                let cur_val = self.cursor.and_then(|c| {
                    let ch = self.wave.changes(idx).ok()?;
                    let k = ch.partition_point(|x| x.0 <= c).checked_sub(1)?;
                    Some(format_value(&ch[k].1, self.radix))
                });
                let label = match cur_val { Some(v) => format!("{name} = {v}"), None => name };
                painter.with_clip_rect(Rect::from_min_size(Pos2::new(area.left(), y), Vec2::new(name_w - 4.0, ROW_H)))
                    .text(Pos2::new(area.left() + 4.0, y + ROW_H / 2.0), Align2::LEFT_CENTER, label, FontId::monospace(12.0), Color32::LIGHT_GRAY);
            }
            if let Some(c) = self.cursor {
                let x = self.x_of(c as f64, wave_rect.left());
                if x >= wave_rect.left() && x <= area.right() {
                    painter.line_segment([Pos2::new(x, area.top()), Pos2::new(x, area.bottom())], Stroke::new(1.0, Color32::YELLOW));
                    painter.text(Pos2::new(x + 3.0, area.top() + 10.0), Align2::LEFT_TOP, self.wave.time_label(c), FontId::proportional(11.0), Color32::YELLOW);
                }
            }
        });
    }
}

fn locate_xezim() -> std::path::PathBuf {
    let sibling = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("xezim")));
    match sibling {
        Some(p) if p.exists() => p,
        _ => "xezim".into(),
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(first) = args.first() else {
        return Err("usage: xezim-wave dump.fst | xezim-wave design.sv [xezim args...]".into());
    };
    let mut child = None;
    let path = if first.ends_with(".fst") {
        first.clone()
    } else {
        let out = std::env::temp_dir().join(format!("xezim-wave-{}.fst", std::process::id()));
        // Short flush interval so the dump grows while the simulation runs.
        let ch = std::process::Command::new(locate_xezim()).env("XEZIM_FST_FLUSH_SECS", "0.25").arg("--fst").arg(&out).args(&args).spawn().map_err(|e| format!("cannot run xezim: {e}"))?;
        child = Some(ch);
        // The header lands as soon as the dump opens; wait for a readable file.
        let t = std::time::Instant::now();
        while Wave::open(&out.to_string_lossy()).is_err() {
            if let Ok(Some(st)) = child.as_mut().unwrap().try_wait() {
                return Err(format!("xezim exited with {st} before writing a dump"));
            }
            if t.elapsed().as_secs() > 60 { return Err("timed out waiting for the dump".into()); }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        out.to_string_lossy().into_owned()
    };
    let app = App::new(path, child)?;
    eframe::run_native("xezim-wave", eframe::NativeOptions::default(), Box::new(|_| Ok(Box::new(app)))).map_err(|e| e.to_string())
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(c) = &mut self.child {
            let _ = c.kill(); // closing the window ends the simulation it started
        }
    }
}
