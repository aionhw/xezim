//! xezim-wave: native viewer for FST dumps.
//!   xezim-wave dump.fst              open a dump
//!   xezim-wave design.sv [args...]   run `xezim --fst <tmp> design.sv args...`, then open it
mod cmd;
mod cov;
mod covui;
mod ctl;
mod expr;
mod json;
mod model;
mod msgs;
mod png;
#[cfg(test)]
mod testutil;
mod view;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use model::{Radix, Scope, Wave, is_unknown};
use view::{Line, PALETTE, Row, View};

const ROW_H: f32 = 24.0;
const RULER_H: f32 = 22.0;
const MAX_MSGS: usize = 100_000; // log messages kept for the timeline and the Messages pane
const KEEP_MSGS: usize = 20_000; // of those, the first ones, which are never dropped
const CURSOR_COLORS: [Color32; 4] = [
    Color32::from_rgb(240, 150, 60),
    Color32::from_rgb(220, 100, 220),
    Color32::from_rgb(120, 220, 120),
    Color32::from_rgb(130, 170, 255),
];

/// What the scope tree reports back each frame.
#[derive(Default)]
struct TreeOut {
    add: Vec<(usize, Option<String>)>, // signals clicked (and the group for a scope double-click)
    visible: Vec<usize>,               // signals on screen, whose values are wanted
}

/// The payload while a signal is dragged from the tree to the waveform window.
struct TreeDrag(usize);

/// A remembered view: where it starts, how zoomed it is, and the cursor.
struct Bookmark {
    name: String,
    t0: f64,
    per_px: f64,
    cursor: Option<u64>,
}

/// A virtual signal: a name and the expression it is computed from.
struct Virt {
    name: String,
    expr: String,
    failed: bool, // the last attempt failed: not retried until a reload, so no log spam
    sources: Vec<usize>, // the signals it is computed from
    fp: usize,    // their change count when it was last computed
}

/// A cursor's time being typed in the table.
struct EditTime {
    key: String,  // which cursor
    text: String, // what has been typed
    fresh: bool,  // the first frame: take focus and select the old value
}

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
    sel: std::collections::BTreeSet<usize>, // all selected rows (sel_row is the primary one)
    sel_anchor: Option<usize>,              // where a shift-click range starts
    undo: Vec<View>,
    redo: Vec<View>,
    last_snap: View, // the view as of the last frame, to see whether an edit happened
    delta_freq: bool, // the difference row shows frequencies instead of times
    unit_x: f32,     // right edge of the tree's Design unit column, as of the last frame
    has_units: bool, // the dump names design units, so the tree shows that column
    tree_values: bool, // show each tree signal's value at the cursor
    pending_reveal: Option<u64>, // a time asked to be shown that the dump has not reached yet
    zoom_hist: Vec<(f64, f64)>, // earlier views (t0, per_px), for zoom last / next
    zoom_fwd: Vec<(f64, f64)>,
    bookmarks: Vec<Bookmark>,
    grid: Option<u64>, // ruler grid spacing in ticks; None: chosen from the zoom
    pending_scale: Option<f32>,
    vars: std::collections::HashMap<String, String>,
    aliases: std::collections::HashMap<String, String>,
    virts: Vec<Virt>,
    edit_time: Option<EditTime>, // a cursor's time being typed into the table
    locked: std::collections::BTreeSet<String>, // cursors that clicks and searches do not move
    active: Option<String>,      // the cursor chosen in the table: clicks, Tab and search move it
    extra: Vec<(String, u64)>,   // named cursors C1, C2, ... beside the cursor and the marker
    snap: bool,                  // clicks snap to the nearest transition of the selected signal
    name_w: f32,                 // width of the name column (drag its edge)
    resizing_names: bool,
    msgs_dropped: usize, // messages dropped from the middle to stay under MAX_MSGS
    msgs: Vec<msgs::Message>, // from the simulation's log, oldest first
    msg_rx: Option<std::sync::mpsc::Receiver<msgs::Raw>>,
    log_rx: Option<std::sync::mpsc::Receiver<String>>, // the simulation's output, for the transcript
    wave_left: f32, // where the waveform starts on screen, as of the last frame
    show_msgs: bool,
    msg_show: [bool; 4], // info, warning, error, fatal: which kinds the pane and markers show
    log_unit: Option<i8>, // the unit of UVM log times (10^n s); None: the dump's own ticks
    drag_block: Option<std::ops::Range<usize>>, // a whole group being dragged
    range_start: Option<f64>, // time where a drag on the ruler began: zoom to the range
    menu_header: bool,   // the menu is for a group header, not a row
    layout: Option<std::path::PathBuf>, // where this design's window layout is remembered
    drag_cursor: Option<String>, // a cursor line being dragged with the mouse
    drag_row: Option<usize>, // row being dragged to reorder
    selected: Option<usize>, // signal index; Tab / Shift+Tab step through its changes
    sel_row: Option<usize>, // the selected row (a signal or a divider), an index into view.rows
    menu_row: Option<usize>, // the row the right-click menu is for
    edit_text: String,   // the menu's name / divider text box
    edit_group: String,  // the menu's group text box
    filter: String,
    err: String,
    child: Option<std::process::Child>, // the simulation, when we started it
    follow: bool,
    view_w: f32,
    needs_fit: bool, // fit to the real window width on the first frame
    touched: bool,   // the user zoomed or panned: follow keeps the zoom instead of refitting
    last_poll: std::time::Instant,
    launch: Option<Launch>, // how the simulation was started; None for a dump opened as a file
    focus_console: Option<String>, // Ctrl+F: put this in the console line and focus it
    shot_file: Option<String>, // `wave screenshot`: where the PNG goes once the frame comes back
    shot_sent: bool,
    restarting: Option<std::sync::mpsc::Receiver<Result<Spawned, String>>>, // a new simulation being started
    log_filter: String, // the transcript's filter box
    msg_filter: String, // and the messages pane's
    rel_axis: bool,     // the ruler counts from Cursor 1
    rename: Option<RenameEdit>,
    sizes: Sizes,
    persist: bool,   // a real window: write the config files (tests do not)
    no_layout: bool, // --no-layout: no saved layout is read or written this session
    log_gen: u64,    // bumped when lines leave the transcript's front, to rebuild its filter list
    log_cache: std::cell::RefCell<LogCache>,
    cov: Option<cov::Cov>, // xezim_cov.json, once a run has written it
    cov_path: Option<std::path::PathBuf>, // `coverage open`: this file instead of the usual place
    cov_loaded: Option<(std::path::PathBuf, std::time::SystemTime, u64)>, // which file version was read: path, time, size
    cov_job: Option<CovJob>, // the results file being read on a thread
    restart_started: Option<std::time::SystemTime>, // when the last restart began
    cov_fail_names: std::collections::HashSet<String>, // labels of the assertions that failed
    cov_ui: covui::CovUi,
    show_cov: bool,
    msg_assert_only: bool, // the messages pane lists assertion failures only
    started: std::time::SystemTime, // a coverage file older than this is from an earlier run
    last_title: String,
    recent: Vec<String>, // dumps opened lately, newest first
}

impl App {
    fn new(path: String, child: Option<std::process::Child>) -> Result<App, String> {
        let wave = Wave::open(&path)?;
        let has_units = wave.has_units();
        let span = (wave.end - wave.start).max(1) as f64;
        let first = wave.initial_signals(32); // start with something to look at
        let view = View {
            rows: first.into_iter().map(Row::Sig).collect(),
            ..Default::default()
        };
        Ok(App {
            t0: wave.start as f64,
            per_px: span / 900.0,
            wave,
            path,
            last_snap: view.clone(),
            view,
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
            sel: Default::default(),
            sel_anchor: None,
            undo: vec![],
            redo: vec![],
            extra: vec![],
            delta_freq: false,
            unit_x: 0.0,
            has_units,
            tree_values: true,
            pending_reveal: None,
            zoom_hist: vec![],
            zoom_fwd: vec![],
            bookmarks: vec![],
            grid: None,
            pending_scale: None,
            vars: Default::default(),
            aliases: Default::default(),
            virts: vec![],
            edit_time: None,
            locked: Default::default(),
            active: None,
            snap: true,
            name_w: 200.0,
            resizing_names: false,
            msgs: vec![],
            msgs_dropped: 0,
            msg_rx: None,
            log_rx: None,
            wave_left: 0.0,
            show_msgs: false,
            msg_show: [false, true, true, true],
            log_unit: None,
            drag_block: None,
            range_start: None,
            menu_header: false,
            layout: None,
            drag_cursor: None,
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
            launch: None,
            focus_console: None,
            shot_file: None,
            shot_sent: false,
            restarting: None,
            log_filter: String::new(),
            msg_filter: String::new(),
            rel_axis: false,
            rename: None,
            sizes: Sizes::default(),
            persist: false,
            no_layout: false,
            log_gen: 0,
            log_cache: Default::default(),
            cov: None,
            cov_path: None,
            cov_loaded: None,
            cov_job: None,
            restart_started: None,
            cov_fail_names: Default::default(),
            cov_ui: Default::default(),
            show_cov: false,
            msg_assert_only: false,
            started: std::time::SystemTime::now(),
            last_title: String::new(),
            recent: vec![],
        })
    }

    fn reload(&mut self) {
        match Wave::open(&self.path) {
            Ok(mut w) => {
                w.unit_exp = self.wave.unit_exp;
                let old_paths: Vec<String> =
                    self.wave.signals.iter().map(|s| s.path.clone()).collect();
                let sel = self.selected.map(|i| old_paths[i].clone());
                self.has_units = w.has_units();
                self.wave = w;
                self.recompute_virtuals(true); // the new dump gets the virtual signals again, in order
                let find = |n: &str| self.wave.signals.iter().position(|s| s.path == n);
                let remapped = {
                    let mut v = std::mem::take(&mut self.view);
                    v.remap(&|i| old_paths[i].clone(), &find);
                    v
                };
                self.selected = sel.as_deref().and_then(find);
                self.view = remapped;
                self.sel_row = self
                    .selected
                    .and_then(|s| self.view.rows.iter().position(|r| *r == Row::Sig(s)));
                self.menu_row = None;
                self.err.clear();
            }
            Err(e) => self.err = e,
        }
    }

    /// Start the simulation again (in a thread: a big design takes seconds to compile, and
    /// the window must stay alive); `finish_restart` swaps it in when it is ready.
    fn restart(&mut self) -> Result<(), String> {
        let l = self
            .launch
            .clone()
            .ok_or("restart: this dump was not started by this window")?;
        if self.restarting.is_some() {
            return Err("restart: already starting".into());
        }
        self.restart_started = Some(std::time::SystemTime::now());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let r = spawn_sim(&l);
            if let Err(std::sync::mpsc::SendError(Ok(s))) = tx.send(r) {
                let mut c = s.child; // the window closed meanwhile: do not leave it running
                let _ = c.kill();
                let _ = c.wait();
            }
        });
        self.restarting = Some(rx);
        self.log.push("restarting...".into());
        Ok(())
    }

    /// Show the new run in this window: rows, colours, groups and virtual signals stay,
    /// the new dump replaces the old.
    fn finish_restart(&mut self) {
        let Some(rx) = &self.restarting else { return };
        let s = match rx.try_recv() {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => {
                self.restarting = None; // the old run is as it was
                return self.log.push(format!("error: restart: {e}"));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => {
                self.restarting = None;
                return self
                    .log
                    .push("error: restart: the start-up thread ended".into());
            }
        };
        self.restarting = None;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
            remove_dump(&self.path); // only a dump this window made, never one it was given
        }
        (self.child, self.ctl, self.path) = (Some(s.child), s.ctl, s.path);
        (self.msg_rx, self.log_rx) = (Some(s.msg_rx), Some(s.log_rx));
        self.msgs.clear();
        self.msgs_dropped = 0;
        // From when the restart began: the new run may already have ended and written its file.
        let since = self
            .restart_started
            .take()
            .unwrap_or_else(std::time::SystemTime::now);
        self.reset_cov(since);
        self.analog_range.clear();
        self.last_search = None;
        self.pending_reveal = None;
        (self.follow, self.touched, self.needs_fit) = (true, false, true);
        self.reload();
        self.log.push("restarted".into());
    }

    /// Show another dump in this window. A simulation this window started is stopped.
    fn open_dump(&mut self, path: &str) -> Result<(), String> {
        Wave::open(path)?; // unreadable: nothing changes
        self.save_layout(); // the design being left keeps its window
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
            remove_dump(&self.path);
        }
        (self.launch, self.ctl, self.msg_rx, self.log_rx) = (None, None, None, None);
        self.restarting = None;
        self.path = path.to_string();
        (self.msgs, self.msgs_dropped) = (vec![], 0);
        self.reset_cov(std::time::SystemTime::now());
        self.analog_range.clear();
        self.last_search = None;
        self.pending_reveal = None;
        (self.follow, self.touched, self.needs_fit) = (false, false, true);
        self.virts.clear(); // the old design's; its layout brings back the new one's
        self.reload();
        self.restore_layout(); // this design's own window, if it has one
        push_recent(&mut self.recent, path);
        self.save_recent();
        self.log.push(format!("opened {path}"));
        Ok(())
    }

    /// `x`: the next radix (hex, bin, dec, signed) for the selected rows.
    fn cycle_radix(&mut self) {
        let rows: Vec<usize> = if self.sel.is_empty() {
            self.sel_row.into_iter().collect()
        } else {
            self.sel.iter().copied().collect()
        };
        let sigs: Vec<usize> = rows
            .iter()
            .filter_map(|&r| match self.view.rows.get(r) {
                Some(Row::Sig(s)) => Some(*s),
                _ => None,
            })
            .collect();
        let Some(&first) = sigs.first() else { return };
        const ORDER: [Radix; 4] = [Radix::Hex, Radix::Bin, Radix::Dec, Radix::Signed];
        let cur = self.radix_of(first);
        let next = ORDER
            .iter()
            .position(|&r| r == cur)
            .map_or(ORDER[0], |k| ORDER[(k + 1) % ORDER.len()]);
        for s in sigs {
            self.view.radix.insert(s, next);
        }
    }

    /// `c`: zoom to the span between the outermost cursors.
    fn zoom_cursors(&mut self) {
        let mut ts: Vec<u64> = self
            .cursor
            .into_iter()
            .chain(self.marker)
            .chain(self.extra.iter().map(|e| e.1))
            .collect();
        ts.sort_unstable();
        let (Some(&a), Some(&b)) = (ts.first(), ts.last()) else {
            return self.log.push("zoom cursors: no cursors".into());
        };
        if b <= a {
            return self
                .log
                .push("zoom cursors: needs two cursors at different times".into());
        }
        self.push_zoom();
        let span = (b - a) as f64;
        self.per_px = span * 1.1 / self.view_w.max(1.0) as f64;
        self.t0 = a as f64 - span * 0.05;
        self.touched = true;
        self.pending_reveal = None;
        self.clamp_view();
    }

    /// The signals a command works on: those matching `pat`, else the selected rows, else
    /// every signal row.
    fn targets(&self, pat: Option<&str>) -> Result<Vec<usize>, String> {
        if let Some(p) = pat {
            let m = self.matching(p);
            return if m.is_empty() {
                Err(format!("no signal matches '{p}'"))
            } else {
                Ok(m)
            };
        }
        let sig = |r: usize| match self.view.rows.get(r) {
            Some(Row::Sig(s)) => Some(*s),
            _ => None,
        };
        let picked: Vec<usize> = self.sel.iter().filter_map(|&r| sig(r)).collect();
        Ok(if picked.is_empty() {
            (0..self.view.rows.len()).filter_map(sig).collect()
        } else {
            picked
        })
    }

    /// The span the cursors mark (the first to the last), else the whole dump.
    fn window(&self) -> (u64, u64) {
        let mut ts: Vec<u64> = self
            .cursor
            .into_iter()
            .chain(self.marker)
            .chain(self.extra.iter().map(|e| e.1))
            .collect();
        ts.sort_unstable();
        match (ts.first(), ts.last()) {
            (Some(&a), Some(&b)) if b > a => (a, b),
            _ => (self.wave.start, self.wave.end),
        }
    }

    /// `wave stats`: one line per signal about what it did between the cursors.
    fn show_stats(&mut self, pat: Option<&str>) -> Result<(), String> {
        let idxs = self.targets(pat)?;
        let (a, b) = self.window();
        self.wave.ensure(&idxs)?;
        self.log.push(format!(
            "stats {} .. {}",
            self.wave.time_label(a),
            self.wave.time_label(b)
        ));
        for i in idxs {
            let st = model::stats(self.wave.cached(i).ok_or("not loaded")?, a, b);
            let r = self.radix_of(i);
            let fmt = |v: &Vec<u8>| self.view.format(r, v);
            let mut line = format!("{}: {} changes", self.wave.signals[i].path, st.changes);
            if self.wave.signals[i].width == 1 {
                line += &format!(", {} rising", st.rising);
                if let Some(p) = st.period {
                    line += &format!(", period {}", self.wave.time_label(p));
                    if let Some(f) = model::freq_label(p, self.wave.timescale_exp) {
                        line += &format!(" ({f})");
                    }
                }
                if let Some(h) = st.high {
                    line += &format!(", high {:.0}%", h * 100.0);
                }
            } else {
                if let Some((lo, hi)) = st.range {
                    line += &format!(", min {lo} max {hi}");
                }
                if let (Some(f), Some(l)) = (&st.first, &st.last) {
                    line += &format!(", {} -> {}", fmt(f), fmt(l));
                    if let (Some(x), Some(y)) = (model::as_number(f), model::as_number(l)) {
                        line += &format!(" ({:+})", y - x);
                    }
                }
            }
            self.log.push(line);
        }
        Ok(())
    }

    /// `wave export`: a CSV file with a row at every time any of the signals changed
    /// between the cursors, the values in each signal's radix.
    fn export_csv(&mut self, file: &str, pat: Option<&str>) -> Result<(), String> {
        use std::io::Write;
        let idxs = self.targets(pat)?;
        export_size_ok(idxs.len())?;
        let (a, b) = self.window();
        self.wave.ensure(&idxs)?;
        let mut times = vec![a];
        for &i in &idxs {
            let ch = self.wave.cached(i).ok_or("not loaded")?;
            times.extend(ch.iter().map(|c| c.0).filter(|t| (a..=b).contains(t)));
        }
        times.sort_unstable();
        times.dedup();
        let unit = model::unit_name(self.wave.display_unit_exp());
        let mut out = std::io::BufWriter::new(
            std::fs::File::create(file).map_err(|e| format!("{file}: {e}"))?,
        );
        let mut head = vec![format!("time ({unit})")];
        head.extend(
            idxs.iter()
                .map(|&i| model::csv_field(&self.wave.signals[i].path)),
        );
        let io = |e: std::io::Error| format!("{file}: {e}");
        writeln!(out, "{}", head.join(",")).map_err(io)?;
        let mut at = vec![0usize; idxs.len()]; // per signal: changes at or before the time
        for &t in &times {
            // the time as a number in the display unit: the label without its unit
            let label = self.wave.time_label(t);
            let mut row = vec![
                label
                    .trim_end_matches(|c: char| c.is_alphabetic())
                    .to_string(),
            ];
            for (k, &i) in idxs.iter().enumerate() {
                let ch = self.wave.cached(i).ok_or("not loaded")?;
                while at[k] < ch.len() && ch[at[k]].0 <= t {
                    at[k] += 1;
                }
                row.push(model::csv_field(
                    &at[k]
                        .checked_sub(1)
                        .map(|j| self.view.format(self.radix_of(i), &ch[j].1))
                        .unwrap_or_default(),
                ));
            }
            writeln!(out, "{}", row.join(",")).map_err(io)?;
        }
        out.flush().map_err(io)?;
        self.log.push(format!(
            "exported {} rows of {} signals to {file}",
            times.len(),
            idxs.len()
        ));
        Ok(())
    }

    fn start_rename(&mut self, row: usize) {
        let text = match self.view.rows.get(row) {
            Some(Row::Sig(s)) => self
                .view
                .alias
                .get(s)
                .cloned()
                .unwrap_or_else(|| self.wave.signals[*s].name.clone()),
            Some(Row::Div(l)) => l.clone(),
            None => return,
        };
        let target = self.view.rows[row].clone();
        self.rename = Some(RenameEdit {
            row,
            target,
            text,
            fresh: true,
        });
    }

    fn apply_rename(&mut self, e: &RenameEdit) {
        let t = e.text.trim().to_string();
        match self.view.rows.get(e.row).cloned() {
            Some(Row::Sig(s)) => {
                if t.is_empty() || t == self.wave.signals[s].name {
                    self.view.alias.remove(&s);
                } else {
                    self.view.alias.insert(s, t);
                }
            }
            Some(Row::Div(_)) => self.view.rows[e.row] = Row::Div(t),
            None => {}
        }
    }

    /// A ruler time: absolute, or from Cursor 1 (`+20ns`, `-5ns`) with the relative axis on.
    fn axis_label(&self, t: f64) -> String {
        let t = t.max(0.0) as u64;
        match self.cursor.filter(|_| self.rel_axis) {
            Some(c) if t >= c => format!("+{}", self.wave.time_label(t - c)),
            Some(c) => format!("-{}", self.wave.time_label(c - t)),
            None => self.wave.time_label(t),
        }
    }

    fn msg_text(&self, i: usize) -> String {
        let m = &self.msgs[i];
        format!(
            "{}  {}  {}  {}",
            self.wave.time_label(m.t),
            m.sev.word(),
            m.scope,
            m.text
        )
    }

    fn save_sizes(&self) {
        if let Some(d) = Self::config_dir() {
            let _ = std::fs::create_dir_all(&d);
            let _ = std::fs::write(d.join("sizes"), self.sizes.to_text());
        }
    }

    /// Note the sizes the user dragged things to, for the next session.
    fn record_sizes(&mut self, ctx: &egui::Context) {
        let panel = |id: &str| {
            egui::containers::panel::PanelState::load(ctx, egui::Id::new(id)).map(|s| s.outer_rect)
        };
        if let Some(r) = panel("console") {
            self.sizes.console = r.height();
        }
        if let Some(r) = panel("messages").filter(|_| self.show_msgs) {
            self.sizes.messages = r.height();
        }
        if let Some(r) = panel("scopes") {
            self.sizes.scopes = r.width();
        }
        self.sizes.names = self.name_w;
        let (rect, maxed) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().maximized));
        self.sizes.maximized = maxed == Some(true);
        // the size to come back to is the normal one, not the maximized one
        if let (Some(r), false) = (rect, self.sizes.maximized) {
            self.sizes.win = Some([r.width(), r.height()]);
        }
    }

    /// Up / Down: select the row above or below, skipping rows folded away in a group.
    fn move_selection(&mut self, down: bool) {
        let shown: Vec<usize> = self
            .view
            .lines()
            .into_iter()
            .filter_map(|l| match l {
                Line::Row(i) => Some(i),
                _ => None,
            })
            .collect();
        let at = self
            .sel_row
            .and_then(|r| shown.iter().position(|&i| i == r));
        let next = match (at, down) {
            (None, true) => shown.first(),
            (None, false) => shown.last(),
            (Some(k), true) => shown.get(k + 1).or(shown.last()),
            (Some(k), false) => shown.get(k.wrapping_sub(1)).or(shown.first()),
        };
        if let Some(&r) = next {
            self.select_row(r);
        }
    }

    /// Alt+Up / Alt+Down: move the selected row one place.
    fn move_row_by(&mut self, down: bool) {
        let Some(r) = self.sel_row else { return };
        let to = if down { r + 1 } else { r.wrapping_sub(1) };
        if to < self.view.rows.len() && r < self.view.rows.len() {
            self.view.move_row(r, to);
            self.select_row(to);
        }
    }

    fn save_recent(&self) {
        if !self.persist {
            return;
        }
        if let Some(d) = Self::config_dir() {
            let _ = std::fs::create_dir_all(&d);
            let _ = std::fs::write(d.join("recent"), self.recent.join("\n") + "\n");
        }
    }

    fn load_recent(&mut self) {
        if let Some(t) =
            Self::config_dir().and_then(|d| std::fs::read_to_string(d.join("recent")).ok())
        {
            self.recent = t
                .lines()
                .filter(|l| !l.is_empty())
                .map(String::from)
                .take(RECENT_MAX)
                .collect();
        }
    }

    /// The transcript lines to show: all, or those matching the filter box.
    fn log_lines(&self) -> Option<Vec<usize>> {
        let f = self.log_filter.trim();
        if f.is_empty() {
            return None;
        }
        let mut c = self.log_cache.borrow_mut();
        if c.filter != f || c.version != self.log_gen || c.scanned > self.log.len() {
            *c = LogCache {
                filter: f.to_string(),
                version: self.log_gen,
                ..Default::default()
            };
        }
        for i in c.scanned..self.log.len() {
            if cmd::wild(f, &self.log[i]) {
                c.idx.push(i);
            }
        }
        c.scanned = self.log.len();
        Some(c.idx.clone())
    }

    /// The name of a virtual signal made from `idx` (a slice or a bit): the leaf name, or the
    /// whole path when another signal has the same leaf, so two never share a name.
    fn virt_name(&self, idx: usize) -> String {
        let g = &self.wave.signals[idx];
        let shared = self
            .wave
            .real_signals()
            .iter()
            .filter(|o| o.name == g.name)
            .count()
            > 1;
        if shared {
            g.path.clone()
        } else {
            g.name.clone()
        }
    }

    /// `/t/cnt[7:4]` or `cnt[3]`: one slice of one signal, as a virtual signal. `None` when
    /// the pattern has no slice.
    fn slice_row(&mut self, pat: &str) -> Result<Option<usize>, String> {
        if !self.matching(pat).is_empty() {
            return Ok(None); // a signal whose own name ends in a bracket (an expanded bit)
        }
        let Some((base, sl)) = pat.strip_suffix(']').and_then(|p| p.rsplit_once('[')) else {
            return Ok(None);
        };
        let nums: Vec<&str> = sl.split(':').collect();
        if nums.len() > 2
            || nums
                .iter()
                .any(|n| n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()))
        {
            return Ok(None);
        }
        let i = self.resolve_signal(base)?;
        let (w, leaf, path) = {
            let g = &self.wave.signals[i];
            (g.width as usize, g.name.clone(), g.path.clone())
        };
        let hi: usize = nums[0].parse().map_err(|_| format!("bad slice [{sl}]"))?;
        let lo: usize = nums
            .get(1)
            .map_or(Ok(hi), |n| n.parse())
            .map_err(|_| format!("bad slice [{sl}]"))?;
        if hi < lo || hi >= w {
            return Err(format!(
                "{leaf}[{sl}]: {leaf} has bits {}..0",
                w.saturating_sub(1)
            ));
        }
        let name = format!("{}[{sl}]", self.virt_name(i));
        let src = format!("/{}", path.replace('.', "/"));
        self.build_virtual(&name, &format!("{src}[{sl}]")).map(Some)
    }

    /// A signal's value at time `t`, as shown in its own radix; None before its first value.
    fn value_text_at(&self, idx: usize, t: u64) -> Option<String> {
        Some(self.view.format(self.radix_of(idx), self.bits_at(idx, t)?))
    }

    fn bits_at(&self, idx: usize, t: u64) -> Option<&Vec<u8>> {
        let c = self.wave.cached(idx)?;
        let k = c.partition_point(|c| c.0 <= t).checked_sub(1)?;
        Some(&c[k].1)
    }

    /// No saved layout and no --script: `local` (a wave.do in the working folder), if it is
    /// there, replaces the default rows.
    fn load_local_do(&mut self, local: &std::path::Path) {
        let saved = self.layout.as_ref().is_some_and(|p| p.exists());
        if self.startup_do.is_none() && !saved && local.exists() {
            self.queue.push_back("wave clear".into());
            self.startup_do = Some(local.display().to_string());
        }
    }

    /// Paths for the clipboard, one per line, as `/top/sub/sig`.
    fn copy_names(&self, idxs: &[usize]) -> String {
        let v: Vec<String> = idxs
            .iter()
            .map(|&t| format!("/{}", self.wave.signals[t].path.replace('.', "/")))
            .collect();
        v.join("\n")
    }

    /// `name = value` lines for the clipboard, at the active cursor (the end without one).
    fn copy_values(&self, idxs: &[usize]) -> String {
        let at = self.active_time().unwrap_or(self.wave.end);
        let v: Vec<String> = idxs
            .iter()
            .map(|&t| {
                let val = self.value_text_at(t, at).unwrap_or_else(|| "-".into());
                format!("{} = {val}", self.wave.signals[t].name)
            })
            .collect();
        v.join("\n")
    }

    /// Open `file:line` in the editor named by $VISUAL or $EDITOR (see `editor_command`).
    fn open_source(&mut self, loc: &str) {
        let (file, line) = loc.rsplit_once(':').unwrap_or((loc, "1"));
        let ed = std::env::var("VISUAL")
            .or_else(|_| std::env::var("EDITOR"))
            .unwrap_or_default();
        let argv = editor_command(&ed, file, line);
        let res = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        match res {
            // not waited for: the editor outlives this click (shortcut: it stays a zombie
            // until the window closes, one per click)
            Ok(_) => self.log.push(format!("opened {loc}: {}", argv.join(" "))),
            Err(e) => self.log.push(format!(
                "error: cannot run {}: {e} (set $VISUAL, e.g. `code -g {{file}}:{{line}}`)",
                argv[0]
            )),
        }
    }

    fn radix_of(&self, idx: usize) -> Radix {
        self.view.radix_of(idx)
    }

    /// Select just this row (a signal or a divider); Tab, r and d follow the selected signal.
    fn select_row(&mut self, row: usize) {
        self.sel = [row].into();
        self.sel_anchor = Some(row);
        self.sel_row = Some(row);
        self.selected = match self.view.rows.get(row) {
            Some(Row::Sig(s)) => Some(*s),
            _ => None,
        };
    }

    /// Ctrl+click: add the row to the selection, or take it out.
    fn toggle_row(&mut self, row: usize) {
        if !self.sel.remove(&row) {
            self.sel.insert(row);
            self.sel_row = Some(row);
            self.selected = match self.view.rows.get(row) {
                Some(Row::Sig(s)) => Some(*s),
                _ => self.selected,
            };
        }
        self.sel_anchor = Some(row);
    }

    /// Shift+click: select every row from the anchor to this one.
    fn select_range(&mut self, row: usize) {
        let from = self.sel_anchor.unwrap_or(row);
        self.sel = (from.min(row)..=from.max(row))
            .filter(|&r| r < self.view.rows.len())
            .collect();
        self.sel_row = Some(row);
        self.selected = match self.view.rows.get(row) {
            Some(Row::Sig(s)) => Some(*s),
            _ => self.selected,
        };
    }

    fn clear_selection(&mut self) {
        self.sel.clear();
        self.sel_row = None;
        self.selected = None;
        self.sel_anchor = None;
    }

    /// The signals a menu or a key acts on: all selected ones when `row` is among them,
    /// else only `row`'s.
    fn menu_targets(&self, row: usize) -> Vec<usize> {
        let rows: Vec<usize> = if self.sel.contains(&row) {
            self.sel.iter().copied().collect()
        } else {
            vec![row]
        };
        rows.into_iter()
            .filter_map(|r| match self.view.rows.get(r) {
                Some(Row::Sig(s)) => Some(*s),
                _ => None,
            })
            .collect()
    }

    fn running(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }

    /// Live update: when the dump file grew, pull in the new changes.
    /// The results file: the one named with `coverage open`, else $XEZIM_COV_DB, else
    /// ./xezim_cov.json. Without `force`, only a file written since this window started is
    /// read (an old one is from an earlier run), and each version of it once.
    fn load_cov(&mut self, force: bool) -> Result<(), String> {
        let path = self
            .cov_path
            .clone()
            .or_else(|| std::env::var_os("XEZIM_COV_DB").map(Into::into))
            .unwrap_or_else(|| "xezim_cov.json".into());
        let shown = path.display().to_string();
        let meta = std::fs::metadata(&path).map_err(|e| format!("coverage: {shown}: {e}"))?;
        let mtime = meta
            .modified()
            .map_err(|e| format!("coverage: {shown}: {e}"))?;
        // The size too: a file caught half-written can have the same time as the finished one.
        let version = (path.clone(), mtime, meta.len());
        if !force
            && (mtime + COV_SLACK < self.started
                || self.cov_loaded.as_ref() == Some(&version)
                || self.cov_job.is_some())
        {
            return Ok(());
        }
        self.cov_loaded = Some(version); // a file that does not parse is not re-read until it changes
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let r = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|t| cov::parse(&t));
            let _ = tx.send(r);
        });
        self.cov_job = Some(CovJob {
            rx,
            shown,
            forced: force,
        });
        Ok(())
    }

    /// Take the result of a read that has finished.
    fn finish_cov(&mut self) {
        let Some(job) = &self.cov_job else { return };
        let r = match job.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("the reading thread ended".into()),
        };
        let job = self.cov_job.take().unwrap();
        match r {
            Ok(c) => {
                let (_, fails, never) = c.counts();
                self.cov_fail_names = c.failing_names();
                self.cov = Some(c);
                self.log.push(format!(
                    "coverage: {}: {fails} failing, {never} cover(s) never hit",
                    job.shown
                ));
            }
            Err(e) if job.forced => self
                .log
                .push(format!("error: coverage: {}: {e}", job.shown)),
            Err(_) => {} // a half-written file: the next version is read when it lands
        }
    }

    /// A new run, or another dump: what the last one wrote is stale. A file written since
    /// `since` is from the new one.
    fn reset_cov(&mut self, since: std::time::SystemTime) {
        (self.cov, self.cov_loaded, self.cov_job) = (None, None, None);
        self.cov_fail_names.clear();
        self.started = since;
    }

    fn cov_window(&mut self, ctx: &egui::Context) {
        if !self.show_cov {
            return;
        }
        let (mut open, mut reload) = (true, false);
        let mut out = covui::Out::default();
        let title = match &self.cov_loaded {
            Some((p, _, _)) => format!("Coverage - {}", p.display()),
            None => "Coverage".into(),
        };
        egui::Window::new(title).id(egui::Id::new("coverage")).open(&mut open).default_size([700.0, 440.0]).show(ctx, |ui| {
            if ui.button("Reload").on_hover_text("read the results file again").clicked() {
                reload = true;
            }
            match &self.cov {
                Some(c) => covui::show(ui, c, &mut self.cov_ui, &mut out),
                None if self.cov_job.is_some() => {
                    ui.weak("reading the results file...");
                }
                None => {
                    ui.weak("no results file yet: xezim writes xezim_cov.json when a run ends (needs a covergroup, an assertion or --code-coverage). `coverage open <file>` reads another.");
                }
            }
        });
        self.show_cov = open;
        if reload {
            if let Err(e) = self.load_cov(true) {
                self.log.push(format!("error: {e}"));
            }
        }
        if let Some(l) = out.open {
            self.open_source(&l);
        }
        if let Some(fwd) = out.jump {
            self.jump_assertion(fwd);
        }
        if let Some(n) = out.messages_for {
            self.msg_filter = n;
            self.show_msgs = true;
        }
    }

    fn poll(&mut self) {
        let _ = self.load_cov(false); // no file yet, or a half-written one: nothing to do
        if self.wave.file_shrunk() {
            // A new run wrote over the file (a script re-ran the simulation): start over on it.
            self.reload();
            self.needs_fit = true;
            return;
        }
        if self.wave.file_changed() {
            match self.wave.refresh() {
                Ok(()) => {
                    self.err.clear();
                    self.retry_reveal();
                    // Only those whose sources grew, and each is recomputed whole (shortcut:
                    // incremental from the last time would be the next step for very long runs).
                    self.recompute_virtuals(false);
                }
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
        let here = self.active_time().unwrap_or(self.t0.max(0.0) as u64);
        let Ok(ch) = self.wave.changes(idx) else {
            return;
        };
        let target = match edge {
            None => model::step_change(ch, here, forward),
            Some(rising) => model::step_edge(ch, here, forward, rising),
        };
        if let Some(t) = target {
            if !self.move_active(t) {
                return;
            }
            let (lo, hi) = (self.t0, self.t0 + self.view_w as f64 * self.per_px);
            if (t as f64) < lo || (t as f64) > hi {
                // off screen: centre it
                self.t0 = t as f64 - self.view_w as f64 * self.per_px / 2.0;
            }
        }
    }

    /// Scroll so that time `t` is on screen (centred when it is not).
    /// A time typed by the user: `5ns`, `1.5us`, or a bare number in the unit the times
    /// are shown in.
    fn parse_cursor_time(&self, s: &str) -> Result<u64, String> {
        let s = s.trim();
        if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.') {
            let n: f64 = s.parse().map_err(|_| format!("bad time '{s}'"))?;
            let scale =
                10f64.powi(self.wave.display_unit_exp() as i32 - self.wave.timescale_exp as i32);
            return Ok((n * scale).round() as u64);
        }
        cmd::parse_time(s, self.wave.timescale_exp)
    }

    /// `2`, `C2` and `Cursor 2` name the same cursor; `1` is the cursor you click with.
    fn cursor_key(s: &str) -> String {
        let s = s.trim();
        if s.eq_ignore_ascii_case("marker") {
            return "Marker".into();
        }
        let n = s
            .trim_start_matches("Cursor")
            .trim_start_matches('C')
            .trim();
        format!("Cursor {n}")
    }

    /// The cursors that exist, in table order: Cursor 1, the marker, the others.
    fn cursor_keys(&self) -> Vec<String> {
        let mut v = vec![];
        if self.cursor.is_some() {
            v.push("Cursor 1".to_string());
        }
        if self.marker.is_some() {
            v.push("Marker".into());
        }
        v.extend(self.extra.iter().map(|(n, _)| n.clone()));
        v
    }

    fn cursor_time(&self, key: &str) -> Option<u64> {
        match key {
            "Cursor 1" => self.cursor,
            "Marker" => self.marker,
            k => self.extra.iter().find(|(n, _)| n == k).map(|(_, t)| *t),
        }
    }

    /// Move a cursor. False when it is locked (or does not exist).
    fn set_cursor_time(&mut self, key: &str, t: u64) -> bool {
        if self.locked.contains(key) {
            return false;
        }
        match key {
            "Cursor 1" => self.cursor = Some(t),
            "Marker" => self.marker = Some(t),
            k => match self.extra.iter_mut().find(|(n, _)| n == k) {
                Some(c) => c.1 = t,
                None => return false,
            },
        }
        true
    }

    /// The unlocked cursor whose line is within 6 pixels of screen x `x`.
    fn cursor_near(&self, x: f32, wave_left: f32) -> Option<String> {
        if x <= wave_left {
            return None;
        }
        self.cursor_keys()
            .into_iter()
            .filter(|k| !self.locked.contains(k))
            .filter_map(|k| {
                let t = self.cursor_time(&k)?;
                let d = (self.x_of(t as f64, wave_left) - x).abs();
                (d <= 6.0).then_some((k, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(k, _)| k)
    }

    /// The cursor a click at `t` should move: the closest one that is not locked.
    /// With no cursor yet, that is Cursor 1 (the click creates it).
    fn nearest_cursor(&self, t: u64) -> Option<String> {
        if self.cursor.is_none() {
            return Some("Cursor 1".into());
        }
        self.cursor_keys()
            .into_iter()
            .filter(|k| !self.locked.contains(k))
            .min_by_key(|k| self.cursor_time(k).map_or(u64::MAX, |c| c.abs_diff(t)))
    }

    /// The cursor chosen in the table, else Cursor 1.
    fn active_key(&self) -> String {
        self.active.clone().unwrap_or_else(|| "Cursor 1".into())
    }

    fn active_time(&self) -> Option<u64> {
        self.cursor_time(&self.active_key())
    }

    /// Move the active cursor (Tab, search and message jumps use this). False when locked.
    fn move_active(&mut self, t: u64) -> bool {
        let key = self.active_key();
        let moved = self.set_cursor_time(&key, t);
        if !moved {
            self.log.push(format!("{key} is locked"));
        }
        moved
    }

    /// `t` moved to the nearest change of the selected signal when one is within 8 pixels.
    fn snap_time(&mut self, t: f64) -> u64 {
        let raw = t.max(0.0).round() as u64;
        let Some(sig) = self.selected else { return raw };
        let tol = 8.0 * self.per_px;
        let Ok(ch) = self.wave.changes(sig) else {
            return raw;
        };
        let k = ch.partition_point(|c| (c.0 as f64) <= t);
        [k.checked_sub(1), Some(k)]
            .into_iter()
            .flatten()
            .filter_map(|j| ch.get(j))
            .map(|c| c.0)
            .min_by(|a, b| (*a as f64 - t).abs().total_cmp(&(*b as f64 - t).abs()))
            .filter(|&c| (c as f64 - t).abs() <= tol)
            .unwrap_or(raw)
    }

    /// A named cursor at `t`, named C1, C2, ...
    fn add_cursor(&mut self, t: u64) {
        // Cursor 1 is the one you click with; the others start at 2, the smallest free number.
        let mut n = 2;
        while self.extra.iter().any(|(c, _)| *c == format!("Cursor {n}")) {
            n += 1;
        }
        self.extra.push((format!("Cursor {n}"), t));
    }

    /// The messages the filters let through, as (time, index), in time order.
    fn visible_msgs(&self) -> Vec<usize> {
        let f = self.msg_filter.trim();
        (0..self.msgs.len())
            .filter(|&i| self.msg_show[self.msgs[i].sev as usize])
            .filter(|&i| !self.msg_assert_only || self.is_assertion(&self.msgs[i]))
            .filter(|&i| {
                f.is_empty()
                    || cmd::wild(f, &self.msgs[i].text)
                    || cmd::wild(f, &self.msgs[i].scope)
            })
            .collect()
    }

    /// Is this message an assertion failure? xezim prints one as `** Error: Assertion error.` (or
    /// the assertion's own `else $error` text) under the assertion's scope, whose last part is
    /// its label; the results file names the ones that failed.
    fn is_assertion(&self, m: &msgs::Message) -> bool {
        m.text.starts_with("Assertion")
            || m.scope
                .rsplit('.')
                .next()
                .is_some_and(|n| !n.is_empty() && self.cov_fail_names.contains(n))
    }

    /// `v`: the next or previous assertion failure, whatever the severity filter shows.
    fn jump_assertion(&mut self, forward: bool) {
        let pool: Vec<usize> = (0..self.msgs.len())
            .filter(|&i| self.is_assertion(&self.msgs[i]))
            .collect();
        self.jump_in(
            forward,
            pool,
            "no more assertion failures in that direction",
        );
    }

    /// Move the cursor to the next (`forward`) or previous message after/before it.
    fn jump_message(&mut self, forward: bool) {
        let v = self.visible_msgs();
        self.jump_in(forward, v, "no more messages in that direction");
    }

    fn jump_in(&mut self, forward: bool, v: Vec<usize>, none: &str) {
        let here = self.active_time().unwrap_or(self.t0.max(0.0) as u64);
        let hit = if forward {
            v.iter().copied().find(|&i| self.msgs[i].t > here)
        } else {
            v.iter().rev().copied().find(|&i| self.msgs[i].t < here)
        };
        match hit {
            Some(i) => {
                let t = self.msgs[i].t;
                if self.move_active(t) {
                    self.reveal(t);
                }
                self.log.push(format!(
                    "{} {} {}",
                    self.wave.time_label(t),
                    self.msgs[i].sev.word(),
                    self.msgs[i].text
                ));
            }
            None => self.log.push(none.into()),
        }
    }

    /// Keep the view inside the recorded time range: no scrolling before the first time or
    /// past the last, and no zooming out beyond the whole dump.
    fn clamp_view(&mut self) {
        let (start, end) = (self.wave.start as f64, self.wave.end as f64);
        let view = (self.view_w as f64).max(1.0);
        self.per_px = self.per_px.min((end - start).max(1.0) / view);
        let shown = view * self.per_px; // the time the window covers
        self.t0 = self.t0.min(end - shown).max(start);
    }

    fn reveal(&mut self, t: u64) {
        // The view cannot go past the end of the dump, so a time the dump has not reached
        // yet (the log runs ahead of the flushed dump) is shown once it has.
        self.pending_reveal = (t > self.wave.end).then_some(t);
        let (lo, hi) = (self.t0, self.t0 + self.view_w as f64 * self.per_px);
        if (t as f64) < lo || (t as f64) > hi {
            self.t0 = t as f64 - self.view_w as f64 * self.per_px / 2.0;
        }
    }

    /// After the dump grew: show a time that was out of reach before.
    fn retry_reveal(&mut self) {
        if let Some(t) = self.pending_reveal.filter(|&t| t <= self.wave.end) {
            self.reveal(t);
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
        let line = match cmd::expand(line, &self.vars, &self.aliases) {
            Ok(l) => l,
            Err(e) => return self.log.push(format!("error: {e}")),
        };
        let c = match cmd::parse(&line) {
            Ok(c) => c,
            Err(e) => return self.log.push(format!("error: {e}")),
        };
        let ts = self.wave.timescale_exp;
        let time = |s: &str| cmd::parse_time(s, ts);
        let res: Result<(), String> = (|| {
            match c {
                Cmd::Nop => {}
                Cmd::Set(name, value) => {
                    if name.is_empty() {
                        let mut v: Vec<String> = self.vars.iter().map(|(k, v)| format!("{k} = {v}")).collect();
                        v.sort();
                        self.log.extend(v);
                    } else {
                        self.vars.insert(name, value);
                    }
                }
                Cmd::Alias(name, text) => {
                    if name.is_empty() {
                        let mut v: Vec<String> = self.aliases.iter().map(|(k, v)| format!("{k} = {v}")).collect();
                        v.sort();
                        self.log.extend(v);
                    } else {
                        self.aliases.insert(name, text);
                    }
                }
                Cmd::WaveTimeUnit(u) => {
                    self.wave.unit_exp = if u == "auto" {
                        None
                    } else {
                        Some(unit_exp(&u).map_err(|_| format!("wave timeunit: '{u}' is not fs, ps, ns, us, ms, s or auto"))?)
                    };
                }
                Cmd::WaveGrid(g) => {
                    self.grid = if g == "auto" { None } else { Some(time(&g)?.max(1)) };
                }
                Cmd::WaveScale(f) => {
                    let f: f32 = f.parse().map_err(|_| format!("wave scale: '{f}' is not a number"))?;
                    if !(0.5..=3.0).contains(&f) {
                        return Err("wave scale: between 0.5 and 3".into());
                    }
                    self.pending_scale = Some(f);
                }
                Cmd::WaveCounts(on) => self.view.counts = on,
                Cmd::WaveTreeValues(on) => self.tree_values = on,
                Cmd::WaveDelta(freq) => self.delta_freq = freq,
                Cmd::WaveRange { pat, min, max } => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    match (min, max) {
                        (Some(lo), Some(hi)) if lo < hi => {
                            for i in m {
                                self.view.range.insert(i, (lo, hi));
                            }
                        }
                        (Some(_), Some(_)) => return Err("wave range: min must be below max".into()),
                        _ => {
                            for i in m {
                                self.view.range.remove(&i);
                            }
                        }
                    }
                }
                Cmd::WaveFormat { pat, format } => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    for i in m {
                        match format.as_str() {
                            "literal" => {
                                self.view.analog.remove(&i);
                                self.view.event.remove(&i);
                            }
                            "analog-step" | "analog" => {
                                self.view.event.remove(&i);
                                self.view.analog.insert(i);
                                if self.view.height_of(i) == view::ROW_PX {
                                    self.view.set_height(i, 72);
                                }
                            }
                            "event" => {
                                self.view.analog.remove(&i);
                                self.view.event.insert(i);
                            }
                            f => return Err(format!("wave format: '{f}' is not literal, analog-step or event")),
                        }
                    }
                }
                Cmd::WaveVirtual { name, expr, show } => {
                    let idx = self.build_virtual(&name, &expr)?;
                    if show {
                        self.add(idx);
                    }
                    self.log.push(format!("virtual signal {name}: {} bits", self.wave.signals[idx].width));
                }
                Cmd::WaveUnvirtual(name) => {
                    let Some(k) = self.virts.iter().position(|v| v.name == name) else {
                        return Err(format!("no virtual signal '{name}'"));
                    };
                    self.virts.remove(k);
                    if let Some(i) = self.wave.signals.iter().position(|s| s.path == format!("virtual.{name}")) {
                        self.view.rows.retain(|r| *r != Row::Sig(i));
                        self.wave.remove_virtual(i);
                    }
                    self.clear_selection();
                }
                Cmd::WaveExpand(pat) => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    for i in m {
                        let (w, path, name) = {
                            let sg = &self.wave.signals[i];
                            (sg.width as usize, sg.path.clone(), sg.name.clone())
                        };
                        if !(2..=64).contains(&w) {
                            return Err(format!("{name} has {w} bits: expand needs a bus of 2 to 64 bits"));
                        }
                        let src = format!("/{}", path.replace('.', "/"));
                        let vname = self.virt_name(i);
                        for bit in (0..w).rev() {
                            let idx = self.build_virtual(&format!("{vname}[{bit}]"), &format!("{src}[{bit}]"))?;
                            self.add(idx);
                            self.view.set_group(idx, Some(name.clone()));
                        }
                    }
                }
                Cmd::Bookmark(args) => match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
                    ["add", n] => {
                        self.bookmarks.retain(|b| b.name != *n);
                        self.bookmarks.push(Bookmark { name: n.to_string(), t0: self.t0, per_px: self.per_px, cursor: self.cursor });
                    }
                    ["set", n, a, b] | ["set", n, a, b, _] => {
                        let (a, b) = (time(a)?, time(b)?);
                        if b <= a {
                            return Err("bookmark: the end must be after the start".into());
                        }
                        let cursor = match args.get(4) {
                            Some(c) => Some(time(c)?),
                            None => None,
                        };
                        self.bookmarks.retain(|x| x.name != *n);
                        self.bookmarks.push(Bookmark {
                            name: n.to_string(),
                            t0: a as f64,
                            per_px: (b - a) as f64 / self.view_w.max(100.0) as f64,
                            cursor,
                        });
                    }
                    ["goto", n] => {
                        let Some(b) = self.bookmarks.iter().find(|b| b.name == *n) else {
                            return Err(format!("no bookmark '{n}'"));
                        };
                        let (t0, per_px, cursor) = (b.t0, b.per_px, b.cursor);
                        self.push_zoom();
                        (self.t0, self.per_px, self.touched) = (t0, per_px, true);
                        if cursor.is_some() {
                            self.cursor = cursor;
                        }
                    }
                    ["delete", n] => self.bookmarks.retain(|b| b.name != *n),
                    ["list"] => {
                        let lines: Vec<String> = self
                            .bookmarks
                            .iter()
                            .map(|b| {
                                let end = (b.t0 + self.view_w as f64 * b.per_px) as u64;
                                format!("{}: {} .. {}", b.name, self.wave.time_label(b.t0 as u64), self.wave.time_label(end))
                            })
                            .collect();
                        self.log.extend(lines);
                    }
                    _ => return Err("wave bookmark add <name> | set <name> <start> <end> [cursor] | goto <name> | delete <name> | list".into()),
                },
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
                    recursive,
                } => {
                    let m = match self.slice_row(&pat)? {
                        Some(i) => vec![i],
                        None if recursive => {
                            // the scope's own signals and all below it (a signal name matches itself)
                            let below = format!("{}/**", pat.trim_end_matches(['/', '.']));
                            let mut m = self.matching(&pat);
                            m.extend(self.matching(&below));
                            m.sort_unstable();
                            m.dedup();
                            m
                        }
                        None => self.matching(&pat),
                    };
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
                    let radix = radix
                        .map(|r| {
                            self.view
                                .radix_by_name(&r)
                                .ok_or(format!("unknown radix '{r}'"))
                        })
                        .transpose()?;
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
                            Some("event") => {
                                self.view.analog.remove(&i);
                                self.view.event.insert(i);
                            }
                            Some("literal") => {
                                self.view.analog.remove(&i);
                                self.view.event.remove(&i);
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
                    if recursive && group.is_none() && m.len() > 1 {
                        // one group per scope, named by it
                        for &i in &m {
                            let p = &self.wave.signals[i].path;
                            if let Some((scope, _)) = p.rsplit_once('.') {
                                let g = format!("/{}", scope.replace('.', "/"));
                                self.view.set_group(i, Some(g));
                            }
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
                    let edge = match value.as_str() {
                        "rising" => Some(Some(true)),
                        "falling" => Some(Some(false)),
                        "change" => Some(None),
                        _ => None,
                    };
                    if let Some(edge) = edge {
                        self.selected = Some(idx);
                        self.last_search = None; // `n` must not repeat an older value search
                        self.step_change(!backward, edge);
                        return Ok(());
                    }
                    if matches!(value.as_str(), "x" | "unknown") {
                        // the next (previous) value with an unknown bit
                        self.selected = Some(idx);
                        self.last_search = None;
                        let here = self.active_time().unwrap_or(self.t0.max(0.0) as u64);
                        let ch = self.wave.changes(idx)?;
                        let t = if backward {
                            ch.iter().rev().find(|c| c.0 < here && is_unknown(&c.1)).map(|c| c.0)
                        } else {
                            ch.iter().find(|c| c.0 > here && is_unknown(&c.1)).map(|c| c.0)
                        };
                        let t = t.ok_or("search: no unknown value that way")?;
                        if self.move_active(t) {
                            self.reveal(t);
                        }
                        return Ok(());
                    }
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
                    self.clear_selection();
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
                    self.clear_selection();
                }
                Cmd::SetRadix { pat, radix } => {
                    let m = self.matching(&pat);
                    if m.is_empty() {
                        return Err(format!("no signal matches '{pat}'"));
                    }
                    let r = self.view.radix_by_name(&radix).ok_or(format!(
                        "unknown radix '{radix}' (hex bin dec signed octal ascii, or a defined one)"
                    ))?;
                    for i in m {
                        self.view.radix.insert(i, r);
                    }
                }
                Cmd::RadixDefine { name, pairs } => {
                    let map = pairs
                        .into_iter()
                        .map(|(v, l)| {
                            view::parse_num(&v)
                                .map(|n| (n, l))
                                .ok_or(format!("radix define: '{v}' is not a number"))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    self.view.define_radix(&name, map)?;
                }
                Cmd::WaveNames(m) => {
                    self.view.name_mode = view::NameMode::parse(&m).ok_or(format!(
                        "wave names: '{m}' is not leaf, full or a number of levels"
                    ))?;
                }
                Cmd::Snap(on) => self.snap = on,
                Cmd::CursorLock { name, on } => {
                    let keys = if name == "all" {
                        self.cursor_keys()
                    } else {
                        vec![Self::cursor_key(&name)]
                    };
                    for k in keys {
                        if self.cursor_time(&k).is_none() {
                            return Err(format!("no cursor '{name}'"));
                        }
                        if on {
                            self.locked.insert(k);
                        } else {
                            self.locked.remove(&k);
                        }
                    }
                }
                Cmd::CursorSelect(name) => {
                    if name == "none" {
                        self.active = None;
                    } else {
                        let k = Self::cursor_key(&name);
                        if self.cursor_time(&k).is_none() {
                            return Err(format!("no cursor '{name}'"));
                        }
                        self.active = Some(k);
                    }
                }
                Cmd::CursorAdd(t) => {
                    let t = match t {
                        Some(t) => time(&t)?,
                        None => self
                            .cursor
                            .ok_or("wave cursor add: no time given and no cursor to copy")?,
                    };
                    self.add_cursor(t);
                }
                Cmd::CursorDelete(n) => {
                    if n == "all" {
                        self.extra.clear();
                    } else if let Some(k) = self
                        .extra
                        .iter()
                        .position(|(c, _)| *c == Self::cursor_key(&n))
                    {
                        let (name, _) = self.extra.remove(k);
                        self.locked.remove(&name);
                        if self.active.as_deref() == Some(name.as_str()) {
                            self.active = None;
                        }
                    } else {
                        return Err(format!("no cursor named '{n}'"));
                    }
                }
                Cmd::Messages(args) => match args
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .as_slice()
                {
                    [] | ["show"] => self.show_msgs = true,
                    ["hide"] => self.show_msgs = false,
                    ["clear"] => {
                        self.msgs.clear();
                        self.msgs_dropped = 0;
                    }
                    ["next"] => self.jump_message(true),
                    ["prev"] => self.jump_message(false),
                    ["list"] => {
                        let lines: Vec<String> = self
                            .msgs
                            .iter()
                            .map(|m| {
                                format!(
                                    "{} {} {} {}",
                                    self.wave.time_label(m.t),
                                    m.sev.word(),
                                    m.scope,
                                    m.text
                                )
                            })
                            .collect();
                        self.log.extend(lines);
                    }
                    ["unit", u] => {
                        // `ticks` (or `none`): the log uses the dump's own ticks
                        self.log_unit = match *u {
                            "ticks" | "none" => None,
                            u => Some(
                                unit_exp(u)
                                    .map_err(|_| format!("messages unit: unknown unit '{u}'"))?,
                            ),
                        };
                    }
                    _ => return Err(
                        "messages [show|hide|clear|list|next|prev|unit <fs|ps|ns|us|ms|s|ticks>]"
                            .into(),
                    ),
                },
                Cmd::Zoom(Zoom::Last) => self.zoom_back(),
                Cmd::Zoom(Zoom::Next) => self.zoom_forward(),
                Cmd::Zoom(Zoom::Full) => {
                    self.push_zoom();
                    self.needs_fit = true;
                }
                Cmd::Zoom(z @ (Zoom::In | Zoom::Out)) => {
                    self.push_zoom();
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
                    self.push_zoom();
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
                    let at = self.active_time().unwrap_or(self.wave.end);
                    for i in m {
                        let r = self.radix_of(i);
                        let path = self.wave.signals[i].path.clone();
                        let v = self
                            .wave
                            .changes(i)?
                            .iter()
                            .rev()
                            .find(|c| c.0 <= at)
                            .map(|c| self.view.format(r, &c.1));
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
                Cmd::Restart => self.restart()?,
                Cmd::Open(f) => self.open_dump(&f)?,
                Cmd::Coverage(args) => match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
                    [] | ["show"] => {
                        self.show_cov = true;
                        if self.cov.is_none() {
                            self.load_cov(true)?;
                        }
                    }
                    ["hide"] => self.show_cov = false,
                    ["reload"] => {
                        self.show_cov = true;
                        self.load_cov(true)?;
                    }
                    ["open", f] => {
                        self.cov_path = Some((*f).into());
                        self.show_cov = true;
                        self.load_cov(true)?;
                    }
                    _ => return Err("coverage [show|hide|reload|open <file>]".into()),
                },
                Cmd::WaveAxis(rel) => self.rel_axis = rel,
                Cmd::Stats(p) => self.show_stats(p.as_deref())?,
                Cmd::Export(f, p) => self.export_csv(&f, p.as_deref())?,
                Cmd::Zoom(Zoom::Cursors) => self.zoom_cursors(),
                Cmd::Screenshot(f) => {
                    self.shot_file = Some(f);
                    self.shot_sent = false;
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
        let here = self.active_time().unwrap_or(self.t0.max(0.0) as u64);
        let name = self.wave.signals[idx].name.clone();
        let found = self
            .wave
            .changes(idx)
            .ok()
            .and_then(|ch| model::find_value(ch, here, forward, &bits));
        match found {
            Some(t) => {
                if self.move_active(t) {
                    self.reveal(t);
                }
                self.log.push(format!(
                    "{name} = {} at {}",
                    self.view.format(self.radix_of(idx), &bits),
                    self.wave.time_label(t)
                ));
            }
            None => self.log.push(format!(
                "{name}: no {} change to that value",
                if forward { "later" } else { "earlier" }
            )),
        }
    }

    /// Remember the current view before a deliberate zoom, for `zoom last`.
    fn push_zoom(&mut self) {
        let v = (self.t0, self.per_px);
        if self.zoom_hist.last() != Some(&v) {
            self.zoom_hist.push(v);
            if self.zoom_hist.len() > 100 {
                self.zoom_hist.remove(0);
            }
        }
        self.zoom_fwd.clear();
    }

    fn zoom_back(&mut self) {
        if let Some((t0, per_px)) = self.zoom_hist.pop() {
            self.zoom_fwd.push((self.t0, self.per_px));
            (self.t0, self.per_px) = (t0, per_px);
            self.touched = true;
        }
    }

    fn zoom_forward(&mut self) {
        if let Some((t0, per_px)) = self.zoom_fwd.pop() {
            self.zoom_hist.push((self.t0, self.per_px));
            (self.t0, self.per_px) = (t0, per_px);
            self.touched = true;
        }
    }

    /// The one signal a name in an expression or command means: an exact path, or a
    /// pattern that matches only one.
    fn resolve_signal(&self, name: &str) -> Result<usize, String> {
        let m = self.matching(name);
        let norm = |s: &str| s.replace('/', ".").trim_start_matches('.').to_string();
        let exact: Vec<usize> = m
            .iter()
            .copied()
            .filter(|&i| self.wave.signals[i].path == norm(name))
            .collect();
        match (exact.as_slice(), m.as_slice()) {
            ([i], _) | (_, [i]) => Ok(*i),
            (_, []) => Err(format!("no signal matches '{name}'")),
            (_, many) => Err(format!(
                "'{name}' is ambiguous: {}",
                many.iter()
                    .take(4)
                    .map(|&i| self.wave.signals[i].path.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    /// Compute a virtual signal from its expression and add it (or replace the one with
    /// that name). Returns its signal index.
    fn build_virtual(&mut self, name: &str, text: &str) -> Result<usize, String> {
        let e = expr::parse(text)?;
        let names = expr::signals(&e);
        let mut idxs = vec![];
        for n in &names {
            idxs.push(self.resolve_signal(n)?);
        }
        let widths: std::collections::HashMap<&str, usize> = names
            .iter()
            .map(|n| n.as_str())
            .zip(idxs.iter().map(|&i| self.wave.signals[i].width as usize))
            .collect();
        let width = expr::width(&e, &|n| widths.get(n).copied())?;
        self.wave.ensure(&idxs)?;
        // One result per moment any source changes. The sources' change lists are only
        // borrowed (they can be millions of entries long).
        let out = {
            let series: Vec<&model::Changes> = idxs
                .iter()
                .map(|&i| {
                    self.wave
                        .cached(i)
                        .ok_or(format!("signal {i} is not loaded"))
                })
                .collect::<Result<_, _>>()?;
            let mut times: Vec<u64> = series.iter().flat_map(|s| s.iter().map(|c| c.0)).collect();
            times.sort_unstable();
            times.dedup();
            let mut out: model::Changes = vec![];
            for t in times {
                let env = |n: &str| {
                    let k = names.iter().position(|x| x == n)?;
                    Some(
                        match series[k].partition_point(|c| c.0 <= t).checked_sub(1) {
                            Some(j) => series[k][j].1.clone(),
                            None => vec![b'x'; self.wave.signals[idxs[k]].width as usize],
                        },
                    )
                };
                let v = expr::eval(&e, &env)?;
                if out.last().is_none_or(|l| l.1 != v) {
                    out.push((t, v));
                }
            }
            out
        };
        let fp = self.sources_len(&idxs);
        let idx = self.wave.add_virtual(name, width as u32, out);
        match self.virts.iter_mut().find(|v| v.name == name) {
            Some(v) => {
                v.expr = text.to_string();
                (v.sources, v.fp, v.failed) = (idxs, fp, false);
            }
            None => self.virts.push(Virt {
                name: name.to_string(),
                expr: text.to_string(),
                failed: false,
                sources: idxs,
                fp,
            }),
        }
        Ok(idx)
    }

    /// How many changes the given signals have loaded, together: it grows when a source
    /// got new data, which is when a virtual signal built from them is out of date.
    fn sources_len(&self, idxs: &[usize]) -> usize {
        idxs.iter()
            .map(|&i| self.wave.cached(i).map_or(0, |c| c.len()))
            .sum()
    }

    /// After the dump grew (`force` false: only the virtual signals whose sources got
    /// new changes) or was re-read (`force` true: all of them, their signal numbers changed).
    fn recompute_virtuals(&mut self, force: bool) {
        let todo: Vec<(String, String)> = self
            .virts
            .iter()
            .filter(|v| force || (!v.failed && self.sources_len(&v.sources) != v.fp))
            .map(|v| (v.name.clone(), v.expr.clone()))
            .collect();
        for (name, text) in todo {
            if let Err(e) = self.build_virtual(&name, &text) {
                self.log.push(format!("error: virtual signal {name}: {e}"));
                if let Some(v) = self.virts.iter_mut().find(|v| v.name == name) {
                    v.failed = true;
                }
            }
        }
    }

    /// Zoom by `factor` (>1 zooms in), keeping time `t` at the same screen position.
    fn zoom_at(&mut self, t: f64, factor: f64) {
        self.touched = true;
        self.pending_reveal = None;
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
        // Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z. The shifted pattern first: a plain Ctrl+Z pattern
        // also matches Ctrl+Shift+Z.
        let (redo_z, undo, redo_y) = ui.input_mut(|i| {
            let m = egui::Modifiers::COMMAND;
            (
                i.consume_key(m | egui::Modifiers::SHIFT, Key::Z),
                i.consume_key(m, Key::Z),
                i.consume_key(m, Key::Y),
            )
        });
        if undo {
            self.undo_edit();
        }
        if redo_z || redo_y {
            self.redo_edit();
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F)) {
            self.focus_console = Some("search ".into());
        }
        // Ctrl+R: run the simulation again (only for one this window started)
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::R))
            && self.launch.is_some()
        {
            self.queue.push_back("restart".into());
        }
        // Up / Down select the row above / below; Alt+Up / Alt+Down move it. Alt first: a plain
        // pattern also matches with Alt held.
        let (aup, adown, up, down) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::ALT, Key::ArrowUp),
                i.consume_key(egui::Modifiers::ALT, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
            )
        });
        if aup || adown {
            self.move_row_by(adown);
        } else if up || down {
            self.move_selection(down);
        }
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
                    p(Key::M),
                    p(Key::A),
                    p(Key::X),
                    p(Key::C),
                    p(Key::F2),
                    p(Key::V),
                ],
                i.modifiers.shift,
            )
        });
        let [
            fit,
            plus,
            minus,
            z,
            home,
            end,
            r,
            d,
            del,
            esc,
            n,
            m,
            a,
            x,
            c,
            f2,
            v,
        ] = pressed;
        if v {
            self.jump_assertion(!shift);
        }
        if x {
            self.cycle_radix();
        }
        if c {
            self.zoom_cursors();
        }
        if f2 {
            if let Some(r) = self.sel_row {
                self.start_rename(r);
            }
        }
        // Ctrl+C copies the selected rows' paths; Ctrl+V adds the paths on the clipboard.
        if !ui.ctx().egui_wants_keyboard_input() {
            let (copy, paste) = ui.input(|i| {
                let mut paste = None;
                for e in &i.events {
                    if let egui::Event::Paste(t) = e {
                        paste = Some(t.clone());
                    }
                }
                (
                    i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                    paste,
                )
            });
            // not over a text copy: a selection in the transcript is egui's to copy
            let text_selected = ui
                .ctx()
                .plugin::<egui::text_selection::LabelSelectionState>()
                .lock()
                .has_selection();
            if copy && !self.sel.is_empty() && !text_selected {
                if let Ok(t) = self.targets(None) {
                    ui.ctx().copy_text(self.copy_names(&t));
                }
            }
            // only lines that are paths: other text on the clipboard is not a command
            for l in paste.iter().flat_map(|t| t.lines()).take(1000) {
                let path = l.trim();
                if path.starts_with('/') && !self.matching(path).is_empty() {
                    self.queue.push_back(format!("add wave {{{path}}}"));
                }
            }
        }
        // Ctrl+1..9 remember the view and cursors; 1..9 go back to one.
        const NUMS: [Key; 9] = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        let (hit, mods) = ui.input(|i| {
            i.events
                .iter()
                .find_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => NUMS
                        .iter()
                        .position(|k| k == key)
                        .map(|p| (Some(p), *modifiers)),
                    _ => None,
                })
                .unwrap_or((None, egui::Modifiers::NONE))
        });
        let (cmd_down, alt_down) = (mods.command, mods.alt);
        if let (Some(k), false) = (hit, alt_down) {
            let n = (k + 1).to_string();
            if cmd_down {
                self.queue.push_back(format!("wave bookmark add {n}"));
            } else if self.bookmarks.iter().any(|b| b.name == n) {
                self.queue.push_back(format!("wave bookmark goto {n}"));
            }
        }
        if a {
            // another cursor: under the pointer when it is over the waveform, else at the
            // cursor, else in the middle of the view.
            let hover = ui
                .ctx()
                .pointer_hover_pos()
                .filter(|p| p.x > self.wave_left);
            let t = match (hover, self.cursor) {
                (Some(p), _) => self.t0 + (p.x - self.wave_left) as f64 * self.per_px,
                (None, Some(c)) => c as f64,
                (None, None) => self.t0 + self.view_w as f64 * self.per_px / 2.0,
            };
            let t = if self.snap && hover.is_some() {
                self.snap_time(t)
            } else {
                t.max(0.0).round() as u64
            };
            self.add_cursor(t);
        }
        if m {
            self.jump_message(!shift);
        }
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
            self.push_zoom();
            self.needs_fit = true;
        }
        let centre = self.t0 + self.view_w as f64 * self.per_px / 2.0;
        let at = self.cursor.map_or(centre, |c| c as f64);
        if plus || (z && !shift) {
            self.push_zoom();
            self.zoom_at(at, 2.0);
        }
        if minus || (z && shift) {
            self.push_zoom();
            self.zoom_at(at, 0.5);
        }
        // Alt+Left / Alt+Right: back and forward through earlier zooms.
        let (back, fwd) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::ALT, Key::ArrowLeft),
                i.consume_key(egui::Modifiers::ALT, Key::ArrowRight),
            )
        });
        if back {
            self.zoom_back();
        }
        if fwd {
            self.zoom_forward();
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
            let gone = std::mem::take(&mut self.sel);
            if !gone.is_empty() {
                let mut k = 0;
                self.view.rows.retain(|_| {
                    k += 1;
                    !gone.contains(&(k - 1))
                });
                self.clear_selection();
            }
        }
    }

    fn add(&mut self, idx: usize) {
        self.view.add(idx);
    }

    /// The window as a script: the rows, then the zoom and cursors.
    fn config_dir() -> Option<std::path::PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")))
            .map(|d| d.join("xezim-wave"))
    }

    /// Commands typed in earlier sessions, for the Up key.
    fn load_history(&mut self) {
        if let Some(t) =
            Self::config_dir().and_then(|d| std::fs::read_to_string(d.join("history")).ok())
        {
            self.history = t
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(String::from)
                .collect();
        }
    }

    fn save_history(&self) {
        let Some(d) = Self::config_dir().filter(|_| !self.history.is_empty()) else {
            return;
        };
        let keep = self.history.len().saturating_sub(500);
        let _ = std::fs::create_dir_all(&d);
        let _ = std::fs::write(d.join("history"), self.history[keep..].join("\n") + "\n");
    }

    /// Where this design's window layout is remembered: one file per design (named from
    /// a hash of its signal paths, so the same design in a new dump finds it again).
    fn layout_path(&self) -> Option<std::path::PathBuf> {
        let dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config"))
            })?;
        let mut h: u64 = 0xcbf29ce484222325; // FNV-1a
        for s in self.wave.real_signals() {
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
        if !self.persist || self.no_layout {
            return; // a test window, or --no-layout: the saved layouts are left alone
        }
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
        let mut text = self.export_do(false);
        if self.child.is_none() {
            text += &self.view_lines(false); // a finished dump: the cursors are where you left them
        }
        let _ = std::fs::write(p, text);
    }

    /// The window as a script: the rows, then (`with_view`) the zoom and cursors.
    fn export_do(&self, with_view: bool) -> String {
        let mut out = String::from("# xezim-wave: load with `do <file>` or --script <file>\n");
        // Virtual signals first: the rows below refer to them.
        for v in &self.virts {
            out += &format!("wave defvirtual {{{}}} {{{}}}\n", v.name, v.expr);
        }
        out += &self.view.export(&|i| self.wave.signals[i].path.clone());
        if let Some(u) = self.wave.unit_exp {
            out += &format!("wave timeunit {}\n", model::unit_name(u));
        }
        if let Some(g) = self.grid {
            out += &format!("wave grid {}\n", self.wave.time_label(g));
        }
        if self.rel_axis {
            out += "wave axis relative\n";
        }
        if !with_view {
            return out;
        }
        out += &self.view_lines(true);
        out
    }

    /// Bookmarks, (with `zoom`) the zoom, cursors, locks: what a layout of a finished dump
    /// remembers beyond the rows.
    fn view_lines(&self, zoom: bool) -> String {
        let mut out = String::new();
        for b in &self.bookmarks {
            let end = (b.t0 + self.view_w as f64 * b.per_px).max(b.t0 + 1.0) as u64;
            out += &format!(
                "wave bookmark set {{{}}} {} {}",
                b.name,
                self.wave.time_label(b.t0.max(0.0) as u64),
                self.wave.time_label(end)
            );
            if let Some(c) = b.cursor {
                out += &format!(" {}", self.wave.time_label(c));
            }
            out += "\n";
        }
        if zoom {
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
        }
        if let Some(c) = self.cursor {
            out += &format!("wave cursor {}\n", self.wave.time_label(c));
        }
        if let Some(m) = self.marker {
            out += &format!("wave marker {}\n", self.wave.time_label(m));
        }
        for (_, t) in &self.extra {
            out += &format!("wave cursor add {}\n", self.wave.time_label(*t));
        }
        for k in &self.locked {
            out += &format!("wave cursor lock {{{k}}}\n");
        }
        if self.delta_freq {
            out += "wave delta freq\n";
        }
        out
    }

    fn tree(&mut self, ui: &mut egui::Ui, scope: &Scope, depth: usize, out: &mut TreeOut) {
        let f = self.filter.clone();
        let body = |app: &mut App, ui: &mut egui::Ui, out: &mut TreeOut| {
            for c in &scope.children {
                app.tree(ui, c, depth + 1, out);
            }
            for &i in &scope.signals {
                let s = &app.wave.signals[i];
                if !f.is_empty() && !cmd::wild(&f, &s.name) {
                    continue;
                }
                // Only what is on screen gets its value looked up.
                if ui.is_rect_visible(Rect::from_min_size(
                    ui.next_widget_position(),
                    Vec2::new(10.0, 18.0),
                )) {
                    out.visible.push(i);
                }
                let font = ui.style().text_styles[&egui::TextStyle::Button].clone();
                let fmt = |color| egui::text::TextFormat {
                    font_id: font.clone(),
                    color,
                    ..Default::default()
                };
                let mut job = egui::text::LayoutJob::default();
                let (tag, tc) = match s.dir {
                    model::Dir::Input => ("in ", Color32::from_rgb(110, 190, 230)),
                    model::Dir::Output => ("out ", Color32::from_rgb(230, 160, 90)),
                    model::Dir::InOut => ("io ", Color32::from_rgb(190, 140, 230)),
                    model::Dir::None => ("", Color32::GRAY),
                };
                job.append(tag, 0.0, fmt(tc));
                let name = if s.width > 1 {
                    format!("{} [{}]", s.name, s.width)
                } else {
                    s.name.clone()
                };
                job.append(&name, 0.0, fmt(ui.visuals().text_color()));
                if let (true, Some(t)) = (app.tree_values, app.active_time()) {
                    if let Some(ch) = app.wave.cached(i) {
                        if let Some(k) = ch.partition_point(|c| c.0 <= t).checked_sub(1) {
                            job.append(
                                &format!("  = {}", app.view.format(app.radix_of(i), &ch[k].1)),
                                0.0,
                                fmt(Color32::GRAY),
                            );
                        }
                    }
                }
                let r = ui
                    .selectable_label(app.view.has(i), job)
                    .on_hover_text(format!(
                        "{} {}  [{} bits]\nclick to add, drag to place",
                        s.kind, s.path, s.width
                    ))
                    .interact(Sense::click_and_drag());
                if r.clicked() {
                    out.add.push((i, None));
                }
                if r.drag_started() {
                    egui::DragAndDrop::set_payload(ui.ctx(), TreeDrag(i));
                }
            }
        };
        if depth == 0 {
            body(self, ui, out);
        } else {
            let r = egui::CollapsingHeader::new(&scope.name)
                .default_open(depth < 2)
                .show(ui, |ui| body(self, ui, out));
            if !scope.unit.is_empty() {
                // The design unit, right-aligned in its own column.
                ui.painter().text(
                    Pos2::new(self.unit_x, r.header_response.rect.center().y),
                    Align2::RIGHT_CENTER,
                    &scope.unit,
                    FontId::proportional(12.0),
                    Color32::GRAY,
                );
            }
            if r.header_response.double_clicked() {
                // add all of this scope's own signals, as a group named after the scope
                for &i in &scope.signals {
                    if f.is_empty() || cmd::wild(&f, &self.wave.signals[i].name) {
                        out.add.push((i, Some(scope.name.clone())));
                    }
                }
            }
        }
    }

    /// A signal dropped from the tree before row `before`; one already shown is moved.
    fn drop_signal(&mut self, idx: usize, before: usize) {
        let n = self.view.rows.len();
        if let Some(from) = self.view.rows.iter().position(|r| *r == Row::Sig(idx)) {
            let to = if before > from { before - 1 } else { before };
            self.view.move_row(from, to.min(n.saturating_sub(1)));
        } else {
            self.view.rows.insert(before.min(n), Row::Sig(idx));
        }
        self.clear_selection();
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
        if self.view.event.contains(&idx) {
            // Event style: a tick at every change, whatever the value.
            let stroke = Stroke::new(1.2, green);
            let mut last_x = f32::MIN;
            let mut i = first;
            while i < ch.len() && (ch[i].0 as f64) < t_hi {
                let x = left + ((ch[i].0 as f64 - t0) / per_px) as f32;
                if x >= left && x - last_x >= 1.0 {
                    p.line_segment([Pos2::new(x, top), Pos2::new(x, bot)], stroke);
                    last_x = x;
                }
                i += 1;
            }
            return;
        }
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
            let (lo, hi) = self.view.range.get(&idx).copied().unwrap_or((e.1, e.2));
            let ypos = |n: f64| {
                if hi > lo {
                    (bot - ((n - lo) / (hi - lo)) as f32 * (bot - top)).clamp(top, bot)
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
                let mut unknown = is_unknown(&ch[i].1);
                while j + 1 < ch.len()
                    && (ch[j + 1].0 as f64) < t_hi
                    && (left + ((ch[j + 1].0 as f64 - t0) / per_px) as f32) - x0 < 1.0
                {
                    j += 1;
                    unknown |= is_unknown(&ch[j].1);
                }
                // In the signal's own colour (red when an x or z is among them), so a fast
                // clock looks like the same signal zoomed out, not a different kind of mark.
                let c = if unknown {
                    Color32::from_rgb(230, 80, 80)
                } else {
                    green
                };
                p.rect_filled(
                    Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x0 + 1.0, bot)),
                    0.0,
                    c,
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
                let text = self.view.format(radix, v);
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
        self.show_inner(ui);
        self.clamp_view(); // commands, keys and drops may have moved the view
        self.track_edits();
        self.record_sizes(ui.ctx());
        self.cov_window(ui.ctx());
        let name = match self.launch.as_ref().and_then(|l| l.args.first()) {
            Some(d) => d.clone(),
            None => self.path.clone(),
        };
        let file = std::path::Path::new(&name)
            .file_name()
            .map_or(name.clone(), |f| f.to_string_lossy().into_owned());
        let title = window_title(&file, self.running(), &self.wave.time_label(self.wave.end));
        if title != self.last_title {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }

    /// An edit of the window (anything but folding a group) becomes one undo step.
    fn track_edits(&mut self) {
        if self.view.same_edit(&self.last_snap) {
            self.last_snap.collapsed = self.view.collapsed.clone();
            return;
        }
        self.undo
            .push(std::mem::replace(&mut self.last_snap, self.view.clone()));
        self.redo.clear();
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }

    fn undo_edit(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(self.view.clone());
            self.view = prev.clone();
            self.last_snap = prev;
            self.clear_selection();
        }
    }

    fn redo_edit(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(self.view.clone());
            self.view = next.clone();
            self.last_snap = next;
            self.clear_selection();
        }
    }

    fn show_inner(&mut self, ui: &mut egui::Ui) {
        // A .fst file dropped on the window opens it.
        let dropped = ui.input(|i| {
            i.raw.dropped_files.iter().find_map(|f| {
                f.path
                    .clone()
                    .filter(|p| p.extension().is_some_and(|e| e == "fst"))
            })
        });
        if let Some(p) = dropped {
            self.queue.push_back(format!("open {{{}}}", p.display()));
        }
        self.finish_restart();
        self.finish_cov();
        if self.restarting.is_some() || self.cov_job.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.shot_file.is_some() {
            if !self.shot_sent {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                self.shot_sent = true;
            }
            let img = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let (Some(img), Some(f)) = (img, self.shot_file.take()) {
                let [w, h] = img.size;
                let rgba: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
                match std::fs::write(&f, png::encode(w, h, &rgba)) {
                    Ok(()) => self.log.push(format!("saved {f} ({w}x{h})")),
                    Err(e) => self.log.push(format!("error: {f}: {e}")),
                }
            }
        }
        if let Some(f) = self.pending_scale.take() {
            ui.ctx().set_zoom_factor(f);
        }
        // The simulation's own output goes into the transcript, with our command output.
        if let Some(rx) = &self.log_rx {
            self.log.extend(rx.try_iter());
            if self.log.len() > 60_000 {
                self.log.drain(..20_000); // a long UVM run: keep the recent end
                self.log_gen += 1;
            }
        }
        // Messages from the simulation's log, kept in time order.
        let raws: Vec<msgs::Raw> = self
            .msg_rx
            .as_ref()
            .map(|rx| rx.try_iter().collect())
            .unwrap_or_default();
        for r in raws {
            let t = match (r.uvm, self.log_unit) {
                (true, Some(e)) => (r.t as f64
                    * 10f64.powi(e as i32 - self.wave.timescale_exp as i32))
                .round() as u64,
                _ => r.t,
            };
            if self.msgs.len() >= MAX_MSGS {
                // Keep the first KEEP_MSGS (the first failure is the one that matters) and the
                // newest; drop a tenth from between them in one go, not one per message.
                self.msgs.drain(KEEP_MSGS..KEEP_MSGS + MAX_MSGS / 10);
                if self.msgs_dropped == 0 {
                    self.log.push(format!(
                        "messages: over {MAX_MSGS} in the log; the first {KEEP_MSGS} and the newest are kept"
                    ));
                }
                self.msgs_dropped += MAX_MSGS / 10;
            }
            let k = self.msgs.partition_point(|m| m.t <= t);
            self.msgs.insert(
                k,
                msgs::Message {
                    t,
                    sev: r.sev,
                    scope: r.scope,
                    text: r.text,
                    loc: r.loc,
                },
            );
        }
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
        self.clamp_view(); // commands may have moved the view: every panel draws the same one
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
                    self.push_zoom();
                    self.needs_fit = true;
                }
                if ui
                    .add_enabled(!self.zoom_hist.is_empty(), egui::Button::new("Back"))
                    .on_hover_text("the previous zoom (Alt+Left)")
                    .clicked()
                {
                    self.zoom_back();
                }
                if !self.bookmarks.is_empty() {
                    let mut goto = None;
                    egui::ComboBox::from_id_salt("bookmarks")
                        .selected_text("Bookmarks")
                        .show_ui(ui, |ui| {
                            for b in &self.bookmarks {
                                if ui.selectable_label(false, &b.name).clicked() {
                                    goto = Some(b.name.clone());
                                }
                            }
                        });
                    if let Some(n) = goto {
                        self.queue.push_back(format!("wave bookmark goto {{{n}}}"));
                    }
                }
                ui.checkbox(&mut self.follow, "Follow");
                if self.msg_rx.is_some() || !self.msgs.is_empty() {
                    let e = self
                        .msgs
                        .iter()
                        .filter(|m| m.sev >= msgs::Sev::Error)
                        .count();
                    let w = self
                        .msgs
                        .iter()
                        .filter(|m| m.sev == msgs::Sev::Warning)
                        .count();
                    let label = if self.msgs_dropped > 0 {
                        format!("Messages ({e}E {w}W, {} not kept)", self.msgs_dropped)
                    } else {
                        format!("Messages ({e}E {w}W)")
                    };
                    let col = if e > 0 {
                        Color32::from_rgb(235, 90, 90)
                    } else if w > 0 {
                        Color32::from_rgb(235, 210, 80)
                    } else {
                        Color32::GRAY
                    };
                    if ui
                        .selectable_label(self.show_msgs, egui::RichText::new(label).color(col))
                        .clicked()
                    {
                        self.show_msgs = !self.show_msgs;
                    }
                }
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
                if !self.recent.is_empty() {
                    ui.menu_button("Recent", |ui| {
                        for p in self.recent.clone() {
                            if ui.button(&p).clicked() {
                                self.queue.push_back(format!("open {{{p}}}"));
                                ui.close();
                            }
                        }
                    });
                }
                if self.restarting.is_some() {
                    ui.colored_label(Color32::from_rgb(230, 180, 60), "restarting...");
                } else if self.launch.is_some()
                    && ui
                        .button("Restart")
                        .on_hover_text(
                            "run the simulation again; the window keeps its rows (Ctrl+R)",
                        )
                        .clicked()
                {
                    self.queue.push_back("restart".into());
                }
                if ui
                    .selectable_label(self.show_cov, "Coverage")
                    .on_hover_text("assertions, covergroups and code coverage from xezim_cov.json")
                    .clicked()
                {
                    self.queue.push_back(
                        if self.show_cov {
                            "coverage hide"
                        } else {
                            "coverage show"
                        }
                        .into(),
                    );
                }
                ui.checkbox(&mut self.rel_axis, "Δ axis")
                    .on_hover_text("the ruler in time from Cursor 1");
                if ui
                    .button("PNG")
                    .on_hover_text("save the window as xezim-wave.png in the current folder")
                    .clicked()
                {
                    self.queue.push_back("wave screenshot".into());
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
            .default_size(self.sizes.console)
            .show(ui, |ui| {
                // The input line sits at the bottom and the log fills what is above it, so the
                // panel keeps whatever size it is dragged to (egui sizes a panel from its content).
                egui::Panel::bottom("console_input")
                    .show_separator_line(false)
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let input_id = egui::Id::new("console-input");
                        let want_focus = self.focus_console.take();
                        if let Some(t) = &want_focus {
                            self.input = t.clone();
                        }
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut self.input)
                                .id(input_id)
                                .desired_width(f32::INFINITY)
                                .hint_text("xezim> type help")
                                .font(egui::TextStyle::Monospace),
                        );
                        if want_focus.is_some() {
                            r.request_focus();
                            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), input_id) {
                                let n = egui::text::CCursor::new(self.input.chars().count());
                                st.cursor
                                    .set_char_range(Some(egui::text::CCursorRange::one(n)));
                                st.store(ui.ctx(), input_id);
                            }
                        }
                        if r.has_focus() {
                            // Tab completes a command or a signal path. The field must claim Tab, or
                            // egui uses it to move focus.
                            ui.memory_mut(|m| {
                                m.set_focus_lock_filter(
                                    r.id,
                                    egui::EventFilter {
                                        tab: true,
                                        ..Default::default()
                                    },
                                )
                            });
                            if ui
                                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
                            {
                                let paths: Vec<String> =
                                    self.wave.signals.iter().map(|s| s.path.clone()).collect();
                                let c = cmd::complete(&self.input, &paths);
                                if c.options.len() > 1 {
                                    let shown: Vec<&str> =
                                        c.options.iter().take(40).map(String::as_str).collect();
                                    self.log.push(shown.join("  "));
                                }
                                self.input = c.input;
                                // the caret goes to the end of what was completed
                                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                                    let n = self.input.chars().count();
                                    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                                        egui::text::CCursor::new(n),
                                    )));
                                    st.store(ui.ctx(), r.id);
                                }
                            }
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
                // The log fills whatever the input line leaves, so the panel keeps its dragged size.
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.log_filter)
                                    .hint_text("filter")
                                    .desired_width(160.0),
                            );
                            if ui
                                .small_button("copy")
                                .on_hover_text("copy the lines shown")
                                .clicked()
                            {
                                let text: Vec<&str> = match self.log_lines() {
                                    Some(v) => v.iter().map(|&i| self.log[i].as_str()).collect(),
                                    None => self.log.iter().map(String::as_str).collect(),
                                };
                                ui.ctx().copy_text(text.join("\n"));
                            }
                            if ui.small_button("clear").clicked() {
                                self.log.clear();
                                self.log_gen += 1;
                            }
                        });
                        let only = self.log_lines();
                        let count = only.as_ref().map_or(self.log.len(), Vec::len);
                        egui::ScrollArea::vertical()
                            .stick_to_bottom(true)
                            .auto_shrink([false, false])
                            .show_rows(ui, 14.0, count, |ui, rows| {
                                for k in rows {
                                    let l = &self.log[only.as_ref().map_or(k, |v| v[k])];
                                    let mut t = egui::RichText::new(l).monospace().size(12.0);
                                    if let Some(c) = transcript_color(l) {
                                        t = t.color(c);
                                    }
                                    ui.label(t);
                                }
                            });
                    });
            });
        egui::Panel::bottom("help").show(ui, |ui| {
            ui.weak("click: cursor (snaps to the selected signal) · Alt: no snap · shift+click: marker · ctrl+click or a: another cursor · click moves the closest unlocked cursor; in the table under the waveform: click a name to pick a cursor, the padlock to lock it, the time to type one · click/ctrl/shift names: select rows · Ctrl+Z / Ctrl+Y: undo / redo · Tab / Shift+Tab: next/prev change · r d: edges · n: search · m: next message · f: fit · + - z: zoom · Del: remove · drag names or headers: reorder · drag ruler: zoom range · drag the name column's edge: resize · right-click: radix, color, height, event, expand bits, names, group · drag a cursor line · drag a signal from the tree · Alt+Left/Right: previous/next zoom · console: Tab completes, help lists commands");
        });
        if self.show_msgs {
            let mut jump = None;
            let mut open_src = None;
            egui::Panel::bottom("messages")
                .resizable(true)
                .default_size(self.sizes.messages)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (k, label) in ["info", "warning", "error", "fatal"].into_iter().enumerate() {
                            ui.checkbox(&mut self.msg_show[k], label);
                        }
                        ui.checkbox(&mut self.msg_assert_only, "assertions only");
                        if ui.small_button("clear").clicked() {
                            self.msgs.clear();
                            self.msgs_dropped = 0;
                        }
                        ui.add(
                            egui::TextEdit::singleline(&mut self.msg_filter)
                                .hint_text("filter")
                                .desired_width(140.0),
                        );
                        if ui.small_button("copy").on_hover_text("copy the messages shown").clicked() {
                            let text: Vec<String> =
                                self.visible_msgs().into_iter().map(|i| self.msg_text(i)).collect();
                            ui.ctx().copy_text(text.join("\n"));
                        }
                        ui.weak("click a message to put the cursor there · m / Shift+M: next / previous");
                    });
                    // Only the rows on screen are laid out: a regression can print
                    // hundreds of thousands of messages.
                    let shown = self.visible_msgs();
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show_rows(ui, 16.0, shown.len(), |ui, rows| {
                            for &i in &shown[rows] {
                                let m = &self.msgs[i];
                                let text = self.msg_text(i);
                                let label = egui::RichText::new(text).monospace().size(12.0).color(sev_color(m.sev));
                                let mut resp = ui.selectable_label(false, label);
                                if !m.loc.is_empty() {
                                    resp = resp.on_hover_text(format!("double-click: open {}", m.loc));
                                    if resp.double_clicked() {
                                        open_src = Some(m.loc.clone());
                                    }
                                }
                                if resp.clicked() {
                                    jump = Some(m.t);
                                }
                            }
                        });
                });
            if let Some(t) = jump {
                if self.move_active(t) {
                    self.reveal(t);
                }
            }
            if let Some(l) = open_src {
                self.open_source(&l);
            }
        }
        egui::Panel::left("scopes")
            .default_size(self.sizes.scopes)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("find: cnt, c*t, ?lk")
                        .desired_width(f32::INFINITY),
                );
                self.unit_x = ui.min_rect().left() + ui.available_width() - 10.0;
                if self.has_units {
                    // Column headings, like a design hierarchy browser.
                    let (rect, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 16.0), Sense::hover());
                    let p = ui.painter();
                    p.text(
                        rect.left_center() + Vec2::new(4.0, 0.0),
                        Align2::LEFT_CENTER,
                        "Instance",
                        FontId::proportional(12.0),
                        Color32::LIGHT_GRAY,
                    );
                    p.text(
                        Pos2::new(self.unit_x, rect.center().y),
                        Align2::RIGHT_CENTER,
                        "Design unit",
                        FontId::proportional(12.0),
                        Color32::LIGHT_GRAY,
                    );
                }
                let mut out = TreeOut::default();
                egui::ScrollArea::both().show(ui, |ui| {
                    let root = std::mem::take(&mut self.wave.root);
                    self.tree(ui, &root, 0, &mut out);
                    self.wave.root = root;
                });
                for (i, group) in out.add {
                    self.add(i);
                    if group.is_some() {
                        self.view.set_group(i, group);
                    }
                }
                // Values at the cursor: load what is on screen, in one pass, a few at a time.
                if self.tree_values && self.active_time().is_some() {
                    let batch: Vec<usize> = out
                        .visible
                        .into_iter()
                        .filter(|&i| self.wave.cached(i).is_none())
                        .take(48)
                        .collect();
                    if !batch.is_empty() {
                        let _ = self.wave.ensure(&batch);
                    }
                }
            });
        // Cursors, stacked under the names as rows: Now, Cursor 1 (the one you click with),
        // the marker, then the other cursors. Each row has its time in the name column and
        // a labelled box where the cursor is in the waveform. Declared after the scope
        // list so it is exactly as wide as the waveform area above it.
        {
            let mut remove = None;
            let (mut pick_cursor, mut toggle_lock) = (None::<String>, None::<String>);
            let mut toggle_delta = false;
            let (mut start_edit, mut commit, mut edit_done) =
                (None::<String>, None::<(String, String)>, false);
            let mut edit = self.edit_time.take(); // used inside the panel; put back below
            egui::Panel::bottom("cursors").show(ui, |ui| {
                const ROW: f32 = 20.0;
                let w = ui.available_width();
                // (label, time, colour, index into `extra` when removable)
                let mut rows: Vec<(String, Option<u64>, Color32, Option<usize>)> = vec![(
                    "Now".into(),
                    Some(match &self.ctl {
                        Some(c) if !c.state.is_running() => c.state.time(),
                        _ => self.wave.end,
                    }),
                    Color32::LIGHT_GRAY,
                    None,
                )];
                // With two cursors or more: a row that measures the gaps between them.
                let mut times: Vec<u64> = self
                    .cursor_keys()
                    .iter()
                    .filter_map(|k| self.cursor_time(k))
                    .collect();
                times.sort_unstable();
                times.dedup();
                if times.len() >= 2 {
                    rows.push(("Difference".into(), None, Color32::LIGHT_GRAY, None));
                }
                rows.push(("Cursor 1".into(), self.cursor, Color32::YELLOW, None));
                if self.marker.is_some() {
                    rows.push((
                        "Marker".into(),
                        self.marker,
                        Color32::from_rgb(80, 200, 230),
                        None,
                    ));
                }
                for (k, (name, t)) in self.extra.iter().enumerate() {
                    rows.push((
                        name.clone(),
                        Some(*t),
                        CURSOR_COLORS[k % CURSOR_COLORS.len()],
                        Some(k),
                    ));
                }
                let (resp, p) =
                    ui.allocate_painter(Vec2::new(w, rows.len() as f32 * ROW), Sense::hover());
                let r = resp.rect;
                let name_w = self.name_w.clamp(100.0, (w - 120.0).max(100.0));
                let left = r.left() + name_w;
                p.line_segment(
                    [Pos2::new(left, r.top()), Pos2::new(left, r.bottom())],
                    Stroke::new(1.0, Color32::from_gray(60)),
                );
                for (i, (label, t, col, rm)) in rows.iter().enumerate() {
                    let y = r.top() + i as f32 * ROW;
                    let is_cursor = label != "Now" && label != "Difference";
                    let locked = self.locked.contains(label);
                    if i % 2 == 1 {
                        p.rect_filled(
                            Rect::from_min_size(Pos2::new(r.left(), y), Vec2::new(w, ROW)),
                            0.0,
                            Color32::from_white_alpha(6),
                        );
                    }
                    if is_cursor && self.active.as_deref() == Some(label.as_str()) {
                        p.rect_filled(
                            Rect::from_min_size(Pos2::new(r.left(), y), Vec2::new(w, ROW)),
                            0.0,
                            Color32::from_rgba_unmultiplied(80, 120, 200, 70),
                        );
                    }
                    let cy = y + ROW / 2.0;
                    if is_cursor {
                        // Click the name or time to make this the cursor that clicks and
                        // searches move; click again to go back to "closest cursor".
                        let time_x = r.left() + name_w * 0.55 + 6.0;
                        let pick = Rect::from_min_max(
                            Pos2::new(r.left() + 2.0 * ROW, y),
                            Pos2::new(time_x, y + ROW),
                        );
                        if ui
                            .interact(pick, ui.id().with(("cursor-pick", i)), Sense::click())
                            .on_hover_text("select this cursor: clicks and searches move it")
                            .clicked()
                        {
                            pick_cursor = Some(label.clone());
                        }
                        // The padlock: a locked cursor does not move.
                        let lock =
                            Rect::from_min_size(Pos2::new(r.left() + ROW, y), Vec2::new(ROW, ROW));
                        if ui
                            .interact(lock, ui.id().with(("cursor-lock", i)), Sense::click())
                            .on_hover_text(if locked { "unlock" } else { "lock this cursor" })
                            .clicked()
                        {
                            toggle_lock = Some(label.clone());
                        }
                        draw_lock(
                            &p,
                            lock.center(),
                            locked,
                            if locked { *col } else { Color32::from_gray(90) },
                        );
                    }
                    if label == "Difference" {
                        // A line from each cursor to the next, with the gap in the middle:
                        // the time, or (click to switch) the frequency of that period.
                        let row =
                            Rect::from_min_max(Pos2::new(left, y), Pos2::new(r.right(), y + ROW));
                        let resp = ui
                            .interact(row, ui.id().with("delta-row"), Sense::click())
                            .on_hover_text("click: time or frequency");
                        if resp.clicked() {
                            toggle_delta = true;
                        }
                        let (line, ink) =
                            (Stroke::new(1.0, Color32::from_gray(190)), Color32::WHITE);
                        for w in times.windows(2) {
                            let (x1, x2) =
                                (self.x_of(w[0] as f64, left), self.x_of(w[1] as f64, left));
                            if x2 < left || x1 > r.right() {
                                continue;
                            }
                            let (a, b) = (x1.max(left), x2.min(r.right()));
                            p.line_segment([Pos2::new(a, cy), Pos2::new(b, cy)], line);
                            for x in [x1, x2]
                                .into_iter()
                                .filter(|x| *x >= left && *x <= r.right())
                            {
                                p.line_segment(
                                    [Pos2::new(x, cy - 5.0), Pos2::new(x, cy + 5.0)],
                                    line,
                                );
                            }
                            let d = w[1] - w[0];
                            let text = if self.delta_freq {
                                model::freq_label(d, self.wave.timescale_exp).unwrap_or_default()
                            } else {
                                self.wave.time_label(d)
                            };
                            let g = p.layout_no_wrap(text, FontId::monospace(11.0), ink);
                            let c = Pos2::new((a + b) / 2.0, cy);
                            let bx = Rect::from_center_size(c, g.size() + Vec2::new(8.0, 2.0));
                            p.rect_filled(bx, 2.0, Color32::from_gray(25));
                            p.galley(bx.min + Vec2::new(4.0, 1.0), g, ink);
                        }
                    }
                    p.text(
                        Pos2::new(r.left() + name_w * 0.55, cy),
                        Align2::RIGHT_CENTER,
                        label,
                        FontId::monospace(12.0),
                        *col,
                    );
                    // The time: click it and type a number (or `5ns`) to jump this cursor there.
                    let time_r = Rect::from_min_max(
                        Pos2::new(r.left() + name_w * 0.55 + 6.0, y + 1.0),
                        Pos2::new(left - 4.0, y + ROW - 1.0),
                    );
                    let editing = is_cursor && edit.as_ref().is_some_and(|e| e.key == *label);
                    if editing {
                        let e = edit.as_mut().unwrap();
                        let id = ui.id().with(("cursor-time-edit", i));
                        let resp = ui.put(
                            time_r,
                            egui::TextEdit::singleline(&mut e.text)
                                .id(id)
                                .font(egui::FontId::monospace(12.0))
                                .horizontal_align(egui::Align::RIGHT),
                        );
                        if e.fresh {
                            resp.request_focus();
                            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                                let n = e.text.chars().count();
                                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                                    egui::text::CCursor::new(0),
                                    egui::text::CCursor::new(n),
                                )));
                                st.store(ui.ctx(), id);
                            }
                            e.fresh = false;
                        } else if resp.lost_focus() {
                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                commit = Some((e.key.clone(), e.text.clone()));
                            }
                            edit_done = true; // Enter applies; Esc or a click elsewhere cancels
                        }
                    } else {
                        if is_cursor
                            && ui
                                .interact(time_r, ui.id().with(("cursor-time", i)), Sense::click())
                                .on_hover_text("click and type a time to move this cursor")
                                .clicked()
                        {
                            start_edit = Some(label.clone());
                        }
                        p.text(
                            Pos2::new(left - 8.0, cy),
                            Align2::RIGHT_CENTER,
                            t.map_or("-".to_string(), |t| self.wave.time_label(t)),
                            FontId::monospace(12.0),
                            Color32::LIGHT_GRAY,
                        );
                    }
                    if let Some(k) = rm {
                        let b = Rect::from_min_size(
                            Pos2::new(r.left() + 4.0, y + 2.0),
                            Vec2::splat(ROW - 4.0),
                        );
                        if ui
                            .put(b, egui::Button::new("x").small().frame(false))
                            .on_hover_text("remove this cursor")
                            .clicked()
                        {
                            remove = Some(*k);
                        }
                    }
                    // The cursor's time in a box at its place on the time axis.
                    if let Some(t) = t.filter(|_| label != "Now") {
                        let x = self.x_of(t as f64, left);
                        if x >= left && x <= r.right() {
                            let mut text = self.wave.time_label(t);
                            if locked {
                                text += "  locked";
                            }
                            let g = p.layout_no_wrap(text, FontId::monospace(11.0), *col);
                            let bx = Rect::from_center_size(
                                Pos2::new(x, cy),
                                g.size() + Vec2::new(8.0, 2.0),
                            );
                            let bx =
                                bx.translate(Vec2::new((r.right() - bx.right()).min(0.0), 0.0));
                            p.rect_filled(bx, 2.0, Color32::from_gray(25));
                            p.rect_stroke(
                                bx,
                                2.0,
                                Stroke::new(1.0, *col),
                                egui::StrokeKind::Inside,
                            );
                            p.galley(bx.min + Vec2::new(4.0, 1.0), g, *col);
                        }
                    }
                }
            });
            // The typed time: Enter jumps the cursor there.
            self.edit_time = if edit_done { None } else { edit };
            if let Some(k) = start_edit {
                let text = self.cursor_time(&k).map_or(String::new(), |t| {
                    // the number alone, in the unit the times are shown in
                    let unit = 10f64
                        .powi(self.wave.timescale_exp as i32 - self.wave.display_unit_exp() as i32);
                    format!("{}", (t as f64 * unit * 1e6).round() / 1e6)
                });
                self.edit_time = Some(EditTime {
                    key: k,
                    text,
                    fresh: true,
                });
            }
            if let Some((k, text)) = commit {
                match self.parse_cursor_time(&text) {
                    Ok(t) => {
                        if self.set_cursor_time(&k, t) {
                            self.reveal(t);
                        } else {
                            self.log.push(format!("{k} is locked"));
                        }
                    }
                    Err(e) => self.log.push(format!("error: {e}")),
                }
            }
            if let Some(k) = remove {
                let (name, _) = self.extra.remove(k);
                self.locked.remove(&name);
                if self.active.as_deref() == Some(name.as_str()) {
                    self.active = None;
                }
            }
            if toggle_delta {
                self.delta_freq = !self.delta_freq;
            }
            if let Some(k) = pick_cursor {
                self.active = if self.active.as_deref() == Some(k.as_str()) {
                    None
                } else {
                    Some(k)
                };
            }
            if let Some(k) = toggle_lock {
                if !self.locked.remove(&k) {
                    self.locked.insert(k);
                }
            }
        }
        egui::CentralPanel::default().show(ui, |ui| {
            let avail = ui.available_size();
            let (resp, painter) = ui.allocate_painter(avail, Sense::click_and_drag());
            let area = resp.rect;
            let name_w = self.name_w.clamp(100.0, (area.width() - 120.0).max(100.0));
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
            self.wave_left = wave_rect.left();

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
            let middle = ui.input(|i| i.pointer.middle_down());
            if resp.drag_started() && !middle {
                // On a row's name: reorder it. On a group header: move the group. On the
                // ruler: zoom to the range. Elsewhere: pan.
                (self.drag_row, self.drag_block, self.range_start) = (None, None, None);
                self.drag_cursor = None;
                self.resizing_names = false;
                // Where the button went down: the pointer has already moved on by the time
                // egui calls it a drag.
                let origin = ui
                    .input(|i| i.pointer.press_origin())
                    .or(resp.interact_pointer_pos());
                if let Some(m) = origin {
                    if m.x > wave_rect.left() && m.y >= wave_rect.top() {
                        // Grab a cursor line (not a locked one) within a few pixels.
                        self.drag_cursor = self.cursor_near(m.x, wave_rect.left());
                    }
                    if self.drag_cursor.is_some() {
                    } else if (m.x - wave_rect.left()).abs() < 6.0 {
                        self.resizing_names = true; // the edge of the name column
                    } else if m.x < wave_rect.left() {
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
            if let Some(k) = self.drag_cursor.clone() {
                if let Some(m) = ui.ctx().pointer_latest_pos() {
                    let t = self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px;
                    let alt = ui.input(|i| i.modifiers.alt);
                    let t = if self.snap && !alt {
                        self.snap_time(t)
                    } else {
                        t.max(0.0).round() as u64
                    };
                    self.set_cursor_time(&k, t);
                }
                if resp.drag_stopped() {
                    self.drag_cursor = None;
                }
            }
            if resp.hover_pos().is_some_and(|m| {
                m.y >= wave_rect.top() && self.cursor_near(m.x, wave_rect.left()).is_some()
            }) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal); // a cursor line can be dragged
            }
            if self.resizing_names {
                if let Some(m) = ui.ctx().pointer_latest_pos() {
                    self.name_w =
                        (m.x - area.left()).clamp(100.0, (area.width() - 120.0).max(100.0));
                }
                if resp.drag_stopped() {
                    self.resizing_names = false;
                }
            }
            if resp
                .hover_pos()
                .is_some_and(|m| (m.x - wave_rect.left()).abs() < 6.0)
                || self.resizing_names
            {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            let pan = if middle
                || (self.drag_row.is_none()
                    && self.drag_block.is_none()
                    && self.range_start.is_none()
                    && !self.resizing_names
                    && self.drag_cursor.is_none())
            {
                resp.drag_delta().x
            } else {
                0.0
            };
            if pan != 0.0
                || scroll.x != 0.0
                || scroll.y != 0.0 && ui.input(|i| i.modifiers.shift)
                || zoom != 1.0
            {
                self.touched = true;
                self.pending_reveal = None; // the user took the view elsewhere
            }
            // Shift + the wheel pans too
            let wheel = if ui.input(|i| i.modifiers.shift) && scroll.x == 0.0 {
                scroll.y
            } else {
                scroll.x
            };
            self.t0 -= (pan + wheel) as f64 * self.per_px;
            self.clamp_view(); // never scroll before the first time or zoom out past the dump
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
                    self.clear_selection();
                } else if let Some(from) = self.drag_row.take() {
                    let to = if below_all {
                        self.view.rows.len().saturating_sub(1)
                    } else {
                        target.unwrap_or(from)
                    };
                    self.view.move_row(from, to);
                    self.clear_selection();
                } else if let (Some(a), Some(m)) = (self.range_start.take(), pos) {
                    let b = self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px;
                    if (b - a).abs() / self.per_px > 4.0 {
                        self.push_zoom();
                        let (lo, hi) = (a.min(b), a.max(b));
                        self.t0 = lo;
                        self.per_px = (hi - lo) / self.view_w.max(100.0) as f64;
                        self.touched = true;
                    }
                }
            }
            if resp.double_clicked() {
                if let Some(m) = resp.interact_pointer_pos() {
                    if m.x < wave_rect.left() && step_button(m.x, wave_rect.left()).is_none() {
                        if let Some(Line::Row(i)) = line_at(m.y) {
                            self.start_rename(i);
                        }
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
                            Some(Line::Row(i)) => {
                                let (ctrl, shift) =
                                    ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                                let step = step_button(m.x, wave_rect.left())
                                    .filter(|_| matches!(self.view.rows.get(i), Some(Row::Sig(_))));
                                if let Some(forward) = step {
                                    self.select_row(i);
                                    self.step_change(forward, None);
                                } else if shift {
                                    self.select_range(i);
                                } else if ctrl {
                                    self.toggle_row(i);
                                } else {
                                    self.select_row(i);
                                }
                            }
                            None => {}
                        }
                    } else {
                        // The row under the click becomes the selected one for Tab / r / d.
                        if let Some(Line::Row(i)) = line {
                            self.select_row(i);
                        }
                        let t = self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px;
                        let (shift, ctrl, alt) =
                            ui.input(|i| (i.modifiers.shift, i.modifiers.command, i.modifiers.alt));
                        // Snap to the selected signal's nearest change (hold Alt to place freely).
                        let t = if self.snap && !alt {
                            self.snap_time(t)
                        } else {
                            t.max(0.0) as u64
                        };
                        if ctrl {
                            self.add_cursor(t);
                        } else if shift {
                            if !self.set_cursor_time("Marker", t) {
                                self.log.push("Marker is locked".into());
                            }
                        } else {
                            // The cursor chosen in the table, else the closest one that is
                            // not locked.
                            let target = self.active.clone().or_else(|| self.nearest_cursor(t));
                            match target {
                                Some(k) if self.set_cursor_time(&k, t) => {}
                                Some(k) => self.log.push(format!("{k} is locked")),
                                None => self.log.push("all cursors are locked".into()),
                            }
                        }
                    }
                }
            }

            // A signal dragged here from the tree: show where it will go, and drop it.
            if egui::DragAndDrop::has_payload_of_type::<TreeDrag>(ui.ctx()) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                if let Some(m) = ui.ctx().pointer_latest_pos().filter(|m| area.contains(*m)) {
                    let below_all = m.y >= wave_rect.top() + total;
                    let before = match line_index_at(m.y).map(|k| lines[k]) {
                        Some(Line::Row(i)) => {
                            let k = line_index_at(m.y).unwrap();
                            if m.y - (wave_rect.top() + tops[k]) > heights[k] / 2.0 {
                                i + 1
                            } else {
                                i
                            }
                        }
                        Some(Line::Header(i)) => i,
                        None => self.view.rows.len(),
                    };
                    let y = wave_rect.top()
                        + if below_all {
                            total
                        } else {
                            line_index_at(m.y).map_or(total, |k| {
                                if m.y - (wave_rect.top() + tops[k]) > heights[k] / 2.0 {
                                    tops[k] + heights[k]
                                } else {
                                    tops[k]
                                }
                            })
                        };
                    painter.line_segment(
                        [Pos2::new(area.left(), y), Pos2::new(wave_rect.left(), y)],
                        Stroke::new(2.0, Color32::from_rgb(90, 200, 120)),
                    );
                    if ui.ctx().input(|i| i.pointer.any_released()) {
                        if let Some(d) = egui::DragAndDrop::take_payload::<TreeDrag>(ui.ctx()) {
                            self.drop_signal(d.0, before);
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
                        if !self.sel.contains(&i) {
                            self.select_row(i); // a right-click inside the selection keeps it
                        }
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
                        self.clear_selection();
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
                        // With several rows selected, the choices apply to all of them.
                        let targets = self.menu_targets(row);
                        if targets.len() > 1 {
                            ui.weak(format!("{} signals selected", targets.len()));
                        }
                        ui.label("Radix");
                        ui.horizontal_wrapped(|ui| {
                            for r in self.view.radix_choices() {
                                let label = match r {
                                    Radix::Named(_) => self.view.radix_name(r),
                                    r => radix_label(r).to_string(),
                                };
                                if ui
                                    .selectable_label(self.radix_of(sel) == r, label)
                                    .clicked()
                                {
                                    for &t in &targets {
                                        self.view.radix.insert(t, r);
                                    }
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
                                    for &t in &targets {
                                        self.view.color.insert(t, c);
                                    }
                                }
                            }
                            if ui.small_button("auto").clicked() {
                                for &t in &targets {
                                    self.view.color.remove(&t);
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Height");
                            for (label, px) in [("1x", 24), ("2x", 48), ("4x", 96)] {
                                if ui
                                    .selectable_label(self.view.height_of(sel) == px, label)
                                    .clicked()
                                {
                                    for &t in &targets {
                                        self.view.set_height(t, px);
                                    }
                                }
                            }
                            {
                                let mut ev = self.view.event.contains(&sel);
                                if ui.checkbox(&mut ev, "event").changed() {
                                    for &t in &targets {
                                        if ev {
                                            self.view.event.insert(t);
                                            self.view.analog.remove(&t);
                                        } else {
                                            self.view.event.remove(&t);
                                        }
                                    }
                                }
                            }
                            if self.wave.signals[sel].width > 1 {
                                let mut on = self.view.analog.contains(&sel);
                                if ui.checkbox(&mut on, "analog").changed() {
                                    for &t in
                                        targets.iter().filter(|&&t| self.wave.signals[t].width > 1)
                                    {
                                        if on {
                                            self.view.analog.insert(t);
                                            self.view.event.remove(&t);
                                            if self.view.height_of(t) == view::ROW_PX {
                                                self.view.set_height(t, 72); // a line needs some height
                                            }
                                        } else {
                                            self.view.analog.remove(&t);
                                        }
                                    }
                                }
                            }
                        });
                        if targets.len() == 1 {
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
                        }
                        ui.horizontal(|ui| {
                            ui.label("Group");
                            let r = ui.text_edit_singleline(&mut self.edit_group);
                            if enter(ui, &r) {
                                for &t in &targets {
                                    self.view
                                        .set_group(t, Some(self.edit_group.trim().to_string()));
                                }
                                self.clear_selection();
                                ui.close();
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Names");
                            for (label, m) in [
                                ("leaf", view::NameMode::Leaf),
                                ("1", view::NameMode::Levels(1)),
                                ("2", view::NameMode::Levels(2)),
                                ("3", view::NameMode::Levels(3)),
                                ("full", view::NameMode::Full),
                            ] {
                                if ui
                                    .selectable_label(self.view.name_mode == m, label)
                                    .clicked()
                                {
                                    self.view.name_mode = m;
                                }
                            }
                        });
                        if (2..=64).contains(&(self.wave.signals[sel].width as usize))
                            && targets.len() == 1
                            && ui.button("Expand bits").clicked()
                        {
                            let p = self.wave.signals[sel].path.replace('.', "/");
                            self.queue.push_back(format!("wave expand {{/{p}}}"));
                            ui.close();
                        }
                        ui.checkbox(&mut self.view.counts, "transition counts");
                        if ui.button("Copy name").clicked() {
                            ui.ctx().copy_text(self.copy_names(&targets));
                            ui.close();
                        }
                        if ui.button("Copy value at cursor").clicked() {
                            ui.ctx().copy_text(self.copy_values(&targets));
                            ui.close();
                        }
                        if ui.button("Insert divider above").clicked() {
                            self.view.rows.insert(row, Row::Div(String::new()));
                            self.clear_selection();
                            ui.close();
                        }
                        if ui.button("Remove from window").clicked() {
                            self.view
                                .rows
                                .retain(|r| !matches!(r, Row::Sig(i) if targets.contains(i)));
                            self.clear_selection();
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
                            self.clear_selection();
                            ui.close();
                        }
                    }
                }
            });

            // Ruler: ~100px between ticks, rounded to 1/2/5 x 10^n.
            let raw = self.per_px * 100.0;
            let mag = 10f64.powf(raw.log10().floor());
            let auto = [1.0, 2.0, 5.0, 10.0]
                .iter()
                .map(|m| m * mag)
                .find(|s| *s >= raw)
                .unwrap_or(raw);
            // A fixed grid, unless it would be packed tighter than 6 pixels.
            let step = self
                .grid
                .map(|g| g as f64)
                .filter(|g| g / self.per_px >= 6.0)
                .unwrap_or(auto);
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
                        self.axis_label(t),
                        FontId::proportional(11.0),
                        Color32::GRAY,
                    );
                }
                t += step;
            }

            // Log messages: a triangle on the ruler, and a faint line down the waveform for
            // warnings and worse.
            let (t_lo, t_hi) = (self.t0, self.t0 + self.view_w as f64 * self.per_px);
            let first = self.msgs.partition_point(|m| (m.t as f64) < t_lo);
            for m in self.msgs[first..]
                .iter()
                .take_while(|m| (m.t as f64) <= t_hi)
            {
                if !self.msg_show[m.sev as usize] {
                    continue;
                }
                let x = self.x_of(m.t as f64, wave_rect.left());
                let c = sev_color(m.sev);
                let y = area.top() + RULER_H;
                let assertion = self.is_assertion(m);
                painter.add(egui::Shape::convex_polygon(
                    if assertion {
                        // a diamond: an assertion failure, among the other messages
                        vec![
                            Pos2::new(x, y - 10.0),
                            Pos2::new(x + 5.0, y - 5.0),
                            Pos2::new(x, y),
                            Pos2::new(x - 5.0, y - 5.0),
                        ]
                    } else {
                        vec![
                            Pos2::new(x - 4.0, y - 8.0),
                            Pos2::new(x + 4.0, y - 8.0),
                            Pos2::new(x, y - 1.0),
                        ]
                    },
                    if assertion {
                        Color32::from_rgb(255, 70, 160)
                    } else {
                        c
                    },
                    Stroke::NONE,
                ));
                if m.sev >= msgs::Sev::Warning || assertion {
                    painter.line_segment(
                        [Pos2::new(x, y), Pos2::new(x, area.bottom())],
                        Stroke::new(
                            1.0,
                            Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 50),
                        ),
                    );
                }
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
                        if self.sel.contains(&i) {
                            painter.rect_filled(
                                full,
                                0.0,
                                Color32::from_rgba_unmultiplied(80, 120, 200, 70),
                            );
                        }
                        // The right-click menu may have removed rows since `lines` was built
                        // this frame; a stale index is skipped and redrawn next frame.
                        let Some(row) = self.view.rows.get(i).cloned() else {
                            continue;
                        };
                        match row {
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
                                let name =
                                    self.view.alias.get(&idx).cloned().unwrap_or_else(|| {
                                        let sg = &self.wave.signals[idx];
                                        self.view.name_mode.label(&sg.path, &sg.name)
                                    });
                                let radix = self.radix_of(idx);
                                let cur_val = self.cursor.and_then(|c| {
                                    let ch = self.wave.changes(idx).ok()?;
                                    let k = ch.partition_point(|x| x.0 <= c).checked_sub(1)?;
                                    Some(self.view.format(radix, &ch[k].1))
                                });
                                let mut label = match cur_val {
                                    Some(v) => format!("{name} = {v}"),
                                    None => name,
                                };
                                if self.view.counts {
                                    // how many changes are in the part of the time axis on screen
                                    let (t_lo, t_hi) =
                                        (self.t0, self.t0 + self.view_w as f64 * self.per_px);
                                    if let Ok(ch) = self.wave.changes(idx) {
                                        let n = ch.partition_point(|c| (c.0 as f64) <= t_hi)
                                            - ch.partition_point(|c| (c.0 as f64) < t_lo);
                                        label += &format!("  ({n})");
                                    }
                                }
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
            for (k, (name, t)) in self.extra.iter().enumerate() {
                let x = self.x_of(*t as f64, wave_rect.left());
                if x >= wave_rect.left() && x <= area.right() {
                    let c = CURSOR_COLORS[k % CURSOR_COLORS.len()];
                    painter.line_segment(
                        [Pos2::new(x, area.top()), Pos2::new(x, area.bottom())],
                        Stroke::new(1.0, c),
                    );
                    painter.text(
                        Pos2::new(x + 3.0, area.top() + 22.0),
                        Align2::LEFT_TOP,
                        name,
                        FontId::proportional(11.0),
                        c,
                    );
                }
            }
            // The name being renamed (F2 or a double-click), as a text box over it.
            if let Some(mut e) = self.rename.take() {
                let k = lines
                    .iter()
                    .position(|l| matches!(l, Line::Row(i) if *i == e.row));
                let mut keep = k.is_some() && self.view.rows.get(e.row) == Some(&e.target);
                if let (Some(k), true) = (k, keep) {
                    let (y, h) = (wave_rect.top() + tops[k], heights[k]);
                    let rect = Rect::from_min_max(
                        Pos2::new(area.left() + 4.0, y + 2.0),
                        Pos2::new(wave_rect.left() - 6.0, y + h - 2.0),
                    );
                    let id = ui.id().with("rename");
                    let r = ui.put(rect, egui::TextEdit::singleline(&mut e.text).id(id));
                    if e.fresh {
                        r.request_focus();
                        if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                            let n = e.text.chars().count();
                            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(n),
                            )));
                            st.store(ui.ctx(), id);
                        }
                        e.fresh = false;
                    } else if r.lost_focus() {
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            self.apply_rename(&e);
                        }
                        keep = false; // Enter applies; Esc or a click elsewhere cancels
                    }
                }
                if keep {
                    self.rename = Some(e);
                }
            }
            // Previous / next change buttons on the row the pointer is over.
            if let Some(m) = resp.hover_pos().filter(|m| {
                m.x < wave_rect.left()
                    && self.drag_row.is_none()
                    && self.drag_block.is_none()
                    && !self.resizing_names
            }) {
                if let (Some(k), Some(Line::Row(i))) = (line_index_at(m.y), line_at(m.y)) {
                    if matches!(self.view.rows.get(i), Some(Row::Sig(_))) {
                        let (y, h) = (wave_rect.top() + tops[k], heights[k]);
                        let cy = y + h / 2.0;
                        let left = wave_rect.left();
                        let bg = Rect::from_min_max(
                            Pos2::new(left - 42.0, cy - 9.0),
                            Pos2::new(left - 6.0, cy + 9.0),
                        );
                        painter.rect_filled(bg, 3.0, Color32::from_rgb(40, 44, 56));
                        for (fwd, cx) in [(false, left - 33.0), (true, left - 15.0)] {
                            let on = step_button(m.x, left) == Some(fwd);
                            let d = if fwd { 4.0 } else { -4.0 };
                            painter.add(egui::Shape::convex_polygon(
                                vec![
                                    Pos2::new(cx - d, cy - 5.0),
                                    Pos2::new(cx - d, cy + 5.0),
                                    Pos2::new(cx + d, cy),
                                ],
                                if on { Color32::WHITE } else { Color32::GRAY },
                                Stroke::NONE,
                            ));
                        }
                    }
                }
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
            // The value under the pointer, with no cursor needed.
            let busy = self.drag_cursor.is_some()
                || self.range_start.is_some()
                || self.drag_row.is_some()
                || self.drag_block.is_some()
                || self.resizing_names;
            if let Some(m) = resp.hover_pos().filter(|m| m.x > wave_rect.left() && !busy) {
                if let Some(Line::Row(i)) = line_at(m.y) {
                    if let Some(&Row::Sig(s)) = self.view.rows.get(i) {
                        let t = (self.t0 + (m.x - wave_rect.left()) as f64 * self.per_px).max(0.0)
                            as u64;
                        let name = self
                            .view
                            .alias
                            .get(&s)
                            .unwrap_or(&self.wave.signals[s].name);
                        let mut text = format!(
                            "{name} = {}   @ {}",
                            self.value_text_at(s, t).unwrap_or_else(|| "-".into()),
                            self.wave.time_label(t)
                        );
                        // a bus: the other radixes too, so there is no switching to read one
                        if let (true, Some(b)) =
                            (self.wave.signals[s].width > 1, self.bits_at(s, t))
                        {
                            use model::format_value as fv;
                            // bin and dec only while they fit: a 256-bit bus in binary is wider
                            // than the window
                            let w = self.wave.signals[s].width;
                            text += &format!("\nhex {}", fv(b, Radix::Hex));
                            if w <= 32 {
                                text += &format!("   bin {}", fv(b, Radix::Bin));
                            }
                            if w <= 64 {
                                text += &format!("   dec {}", fv(b, Radix::Dec));
                            }
                        }
                        let g =
                            painter.layout_no_wrap(text, FontId::monospace(12.0), Color32::WHITE);
                        let size = g.size() + Vec2::splat(8.0);
                        let x = (m.x + 14.0)
                            .min(area.right() - size.x)
                            .max(wave_rect.left());
                        let y = (m.y + 16.0).min(area.bottom() - size.y).max(area.top());
                        let r = Rect::from_min_size(Pos2::new(x, y), size);
                        painter.rect_filled(
                            r,
                            3.0,
                            Color32::from_rgba_unmultiplied(20, 20, 24, 235),
                        );
                        painter.rect_stroke(
                            r,
                            3.0,
                            Stroke::new(1.0, Color32::from_gray(90)),
                            egui::StrokeKind::Inside,
                        );
                        painter.galley(r.min + Vec2::splat(4.0), g, Color32::WHITE);
                    }
                }
            }
        });
    }
}

/// `fs`..`s` as the exponent n of 10^n seconds.
/// Errors red and warnings yellow in the transcript.
fn transcript_color(l: &str) -> Option<Color32> {
    let l = l.trim_start();
    if l.starts_with("UVM_ERROR")
        || l.starts_with("UVM_FATAL")
        || l.starts_with("** Error")
        || l.starts_with("** Fatal")
        || l.starts_with("error:")
    {
        Some(sev_color(msgs::Sev::Error))
    } else if l.starts_with("UVM_WARNING") || l.starts_with("** Warning") {
        Some(sev_color(msgs::Sev::Warning))
    } else {
        None
    }
}

fn sev_color(s: msgs::Sev) -> Color32 {
    match s {
        msgs::Sev::Info => Color32::GRAY,
        msgs::Sev::Warning => Color32::from_rgb(235, 210, 80),
        msgs::Sev::Error => Color32::from_rgb(235, 90, 90),
        msgs::Sev::Fatal => Color32::from_rgb(230, 80, 200),
    }
}

/// A small padlock: closed when locked, with the shackle lifted when not.
fn draw_lock(p: &egui::Painter, c: Pos2, locked: bool, col: Color32) {
    p.rect_filled(
        Rect::from_center_size(c + Vec2::new(0.0, 2.5), Vec2::new(9.0, 6.0)),
        1.0,
        col,
    );
    let (x, y) = (c.x, c.y);
    let right = if locked { y - 0.5 } else { y - 5.5 };
    p.add(egui::Shape::line(
        vec![
            Pos2::new(x - 2.5, y - 0.5),
            Pos2::new(x - 2.5, y - 3.0),
            Pos2::new(x, y - 4.5),
            Pos2::new(x + 2.5, y - 3.0),
            Pos2::new(x + 2.5, right),
        ],
        Stroke::new(1.4, col),
    ));
}

fn radix_label(r: Radix) -> &'static str {
    match r {
        Radix::Hex => "hex",
        Radix::Bin => "bin",
        Radix::Dec => "dec",
        Radix::Signed => "signed",
        Radix::Octal => "oct",
        Radix::Ascii => "ascii",
        Radix::Named(_) => "",
    }
}

/// Copy a stream of the simulation's output to our own, and send what looks like a
/// message to the window.
fn forward_log(
    stream: impl std::io::Read + Send + 'static,
    is_err: bool,
    tx: std::sync::mpsc::Sender<msgs::Raw>,
    lines: std::sync::mpsc::Sender<String>,
) {
    use std::io::{BufRead, Write};
    std::thread::spawn(move || {
        let mut parser = msgs::Parser::default();
        for line in std::io::BufReader::new(stream)
            .lines()
            .map_while(Result::ok)
        {
            // Ignore write errors: the reader of our output may be gone.
            if is_err {
                let _ = writeln!(std::io::stderr().lock(), "{line}");
            } else {
                let _ = writeln!(std::io::stdout().lock(), "{line}");
            }
            let _ = lines.send(msgs::strip_ansi(&line));
            if let Some(m) = parser.feed(&line) {
                let _ = tx.send(m);
            }
        }
    });
}

fn unit_exp(u: &str) -> Result<i8, String> {
    match u {
        "fs" => Ok(-15),
        "ps" => Ok(-12),
        "ns" => Ok(-9),
        "us" => Ok(-6),
        "ms" => Ok(-3),
        "s" => Ok(0),
        u => Err(format!("unknown unit '{u}'")),
    }
}

fn locate_xezim() -> std::path::PathBuf {
    #[cfg(test)]
    return testutil::xezim(); // the tests run under target/.../deps, not beside xezim
    #[cfg(not(test))]
    locate_xezim_beside()
}

#[cfg(not(test))]
fn locate_xezim_beside() -> std::path::PathBuf {
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("xezim")));
    match sibling {
        Some(p) if p.exists() => p,
        _ => "xezim".into(),
    }
}

/// The command that opens `file` at `line`: the editor's own `{file}` / `{line}` where it
/// has them (`code -g {file}:{line}`), else `+line file` (vim, nano, gedit), and the
/// desktop's opener when no editor is set.
fn editor_command(editor: &str, file: &str, line: &str) -> Vec<String> {
    let mut w: Vec<String> = editor.split_whitespace().map(String::from).collect();
    if w.is_empty() {
        return vec!["xdg-open".into(), file.into()];
    }
    if w.iter()
        .any(|a| a.contains("{file}") || a.contains("{line}"))
    {
        return w
            .into_iter()
            .map(|a| a.replace("{file}", file).replace("{line}", line))
            .collect();
    }
    w.extend([format!("+{line}"), file.into()]);
    w
}

/// The sizes the window keeps between sessions.
#[derive(Clone, Debug, PartialEq)]
struct Sizes {
    win: Option<[f32; 2]>,
    maximized: bool, // the window was maximized when it closed
    console: f32,
    messages: f32,
    scopes: f32,
    names: f32,
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes {
            win: None,
            maximized: false,
            console: 170.0,
            messages: 140.0,
            scopes: 280.0,
            names: 200.0,
        }
    }
}

impl Sizes {
    fn parse(t: &str) -> Sizes {
        let mut s = Sizes::default();
        for l in t.lines() {
            let mut w = l.split_whitespace();
            let num = |x: Option<&str>| {
                x.and_then(|v| v.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
            };
            let (Some(k), Some(a)) = (w.next(), num(w.next())) else {
                continue;
            };
            match k {
                "console" => s.console = a.clamp(60.0, 1500.0),
                "messages" => s.messages = a.clamp(60.0, 1500.0),
                "scopes" => s.scopes = a.clamp(100.0, 1500.0),
                "names" => s.names = a.clamp(100.0, 1500.0),
                "maximized" => s.maximized = a != 0.0,
                "win" => {
                    if let Some(b) = num(w.next()) {
                        s.win = Some([a.clamp(400.0, 8000.0), b.clamp(300.0, 8000.0)]);
                    }
                }
                _ => {}
            }
        }
        s
    }

    fn to_text(&self) -> String {
        let mut t = format!(
            "console {}\nmessages {}\nscopes {}\nnames {}\n",
            self.console, self.messages, self.scopes, self.names
        );
        if let Some([w, h]) = self.win {
            t += &format!("win {w} {h}\n");
        }
        if self.maximized {
            t += "maximized 1\n";
        }
        t
    }
}

/// The window's title: the design, a dot while it runs, and how far the dump goes.
fn window_title(name: &str, live: bool, end: &str) -> String {
    format!(
        "{}{name} [{end}] - xezim-wave",
        if live { "● " } else { "" }
    )
}

/// The transcript lines that matched the filter so far (lines are only ever added at the end,
/// so the next frame scans just the new ones).
#[derive(Default)]
struct LogCache {
    filter: String,
    version: u64,
    scanned: usize,
    idx: Vec<usize>,
}

/// A results file being read and parsed off the UI thread (a big design's is megabytes).
struct CovJob {
    rx: std::sync::mpsc::Receiver<Result<cov::Cov, String>>,
    shown: String,
    forced: bool, // asked for (an error is reported), not found by polling (a bad file is skipped)
}

/// A coverage file this much older than the window is from an earlier run. (A file's time
/// comes from a coarse clock, a few milliseconds behind `now`, so a run that ends the moment
/// the window starts must still count.)
const COV_SLACK: std::time::Duration = std::time::Duration::from_millis(100);

/// `wave export` reads every signal it writes into memory and runs on the window's thread.
const EXPORT_MAX: usize = 500;

fn export_size_ok(n: usize) -> Result<(), String> {
    if n > EXPORT_MAX {
        return Err(format!(
            "export: {n} signals is too many (the limit is {EXPORT_MAX}): name a narrower pattern or select fewer rows"
        ));
    }
    Ok(())
}

/// What a double-click or F2 on a name is editing.
struct RenameEdit {
    row: usize,
    target: Row, // what was there when the box opened: a change under it cancels the edit
    text: String,
    fresh: bool,
}

const RECENT_MAX: usize = 8;

/// Put `p` first in the list of recent dumps, once.
fn push_recent(list: &mut Vec<String>, p: &str) {
    list.retain(|x| x != p);
    list.insert(0, p.to_string());
    list.truncate(RECENT_MAX);
}

/// The little previous / next change buttons at the right end of a name:
/// `Some(false)` is previous, `Some(true)` next.
fn step_button(x: f32, wave_left: f32) -> Option<bool> {
    let d = wave_left - x;
    if (24.0..42.0).contains(&d) {
        Some(false)
    } else if (6.0..24.0).contains(&d) {
        Some(true)
    } else {
        None
    }
}

/// Remove a dump this window made, and the control socket that went with it.
fn remove_dump(path: &str) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(std::path::Path::new(path).with_extension("sock"));
}

/// How the simulation behind this window was started, to start it again (`restart`).
#[derive(Clone)]
struct Launch {
    args: Vec<String>, // the design and xezim's own arguments
    interactive: bool, // with run control (-i)
}

struct Spawned {
    child: std::process::Child,
    ctl: Option<ctl::Ctl>,
    msg_rx: std::sync::mpsc::Receiver<msgs::Raw>,
    log_rx: std::sync::mpsc::Receiver<String>,
    path: String, // the dump it writes
}

/// Start xezim on the design, writing a fresh dump, and wait until the dump is readable.
fn spawn_sim(l: &Launch) -> Result<Spawned, String> {
    static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    // A new name per start, so a restart never reads the old run's file.
    let tag = format!(
        "{}-{}",
        std::process::id(),
        RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let out = std::env::temp_dir().join(format!("xezim-wave-{tag}.fst"));
    let sock = std::env::temp_dir().join(format!("xezim-wave-{tag}.sock"));
    let mut cmd = std::process::Command::new(locate_xezim());
    // Short flush interval so the dump grows while the simulation runs.
    cmd.env("XEZIM_FST_FLUSH_SECS", "0.25")
        .arg("--fst")
        .arg(&out);
    if l.interactive {
        cmd.arg("--control").arg(&sock);
    }
    let mut child = cmd
        .args(&l.args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run xezim: {e}"))?;
    // Pass the simulation's output on as before, and read it for messages.
    let (tx, msg_rx) = std::sync::mpsc::channel::<msgs::Raw>();
    let (ltx, log_rx) = std::sync::mpsc::channel::<String>();
    if let Some(o) = child.stdout.take() {
        forward_log(o, false, tx.clone(), ltx.clone());
    }
    if let Some(e) = child.stderr.take() {
        forward_log(e, true, tx, ltx);
    }
    let fail = |child: &mut std::process::Child, e: String| {
        let _ = child.kill(); // do not leave the simulation behind
        let _ = child.wait();
        e
    };
    let mut ctl = None;
    if l.interactive {
        // the simulation waits for us before time 0
        let t = std::time::Instant::now();
        ctl = loop {
            match ctl::Ctl::connect(&sock.to_string_lossy()) {
                Ok(c) => break Some(c),
                Err(e) => {
                    if let Ok(Some(st)) = child.try_wait() {
                        return Err(format!(
                            "xezim exited with {st} before accepting the control connection"
                        ));
                    }
                    if t.elapsed().as_secs() > 120 {
                        return Err(fail(
                            &mut child,
                            format!("cannot connect to the simulation: {e}"),
                        ));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        };
    }
    // The header lands as soon as the dump opens; wait for a readable file.
    let t = std::time::Instant::now();
    while Wave::open(&out.to_string_lossy()).is_err() {
        if let Ok(Some(st)) = child.try_wait() {
            return Err(format!("xezim exited with {st} before writing a dump"));
        }
        if t.elapsed().as_secs() > 60 {
            return Err(fail(&mut child, "timed out waiting for the dump".into()));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(Spawned {
        child,
        ctl,
        msg_rx,
        log_rx,
        path: out.to_string_lossy().into_owned(),
    })
}

fn main() -> Result<(), String> {
    let t_start = std::time::SystemTime::now(); // before the simulation starts: it may end first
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
    let launch = (!first.ends_with(".fst")).then(|| Launch {
        args: args.clone(),
        interactive,
    });
    let (path, child, ctl, msg_rx, log_rx) = match &launch {
        None => (first.clone(), None, None, None, None),
        Some(l) => {
            let s = spawn_sim(l)?;
            (s.path, Some(s.child), s.ctl, Some(s.msg_rx), Some(s.log_rx))
        }
    };
    let mut app = App::new(path, child)?;
    app.persist = true;
    app.started = t_start;
    app.no_layout = fresh;
    app.startup_do = startup_do;
    app.launch = launch;
    if !fresh {
        app.restore_layout();
        // No saved layout and no --script: a wave.do in the working directory is the layout.
        app.load_local_do(std::path::Path::new("wave.do"));
    }
    app.load_history();
    app.load_recent();
    if let Some(t) = App::config_dir().and_then(|d| std::fs::read_to_string(d.join("sizes")).ok()) {
        app.sizes = Sizes::parse(&t);
        app.name_w = app.sizes.names;
    }
    if app.child.is_none() {
        push_recent(&mut app.recent, &app.path.clone());
        app.save_recent();
    }
    app.ctl = ctl;
    app.msg_rx = msg_rx;
    app.log_rx = log_rx;
    let mut options = eframe::NativeOptions::default();
    if let Some(w) = app.sizes.win {
        options.viewport = options.viewport.with_inner_size(w);
    }
    options.viewport = options.viewport.with_maximized(app.sizes.maximized);
    eframe::run_native("xezim-wave", options, Box::new(|_| Ok(Box::new(app))))
        .map_err(|e| e.to_string())
}

impl Drop for App {
    fn drop(&mut self) {
        self.save_layout();
        self.save_history();
        if self.persist {
            self.save_sizes();
        }
        if let Some(c) = &mut self.child {
            let _ = c.kill(); // closing the window ends the simulation it started
            let _ = c.wait();
            remove_dump(&self.path); // and its temporary dump and socket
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
    /// The counter dump: `cnt` changes at 0, 5, 15, 25, ...
    #[test]
    fn tab_and_shift_tab_step_through_changes() {
        let p = crate::testutil::dump();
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
        let p = crate::testutil::dump();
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
        let p = crate::testutil::dump();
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

    fn with_dump() -> App {
        App::new(crate::testutil::dump(), None).unwrap()
    }

    #[test]
    fn search_finds_values_forward_and_back() {
        let mut app = with_dump();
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
        let mut app = with_dump();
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
        let p = crate::testutil::dump();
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
        let mut app = with_dump();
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

    fn key_event(k: Key, mods: Modifiers) -> Vec<Event> {
        [true, false]
            .map(|pressed| Event::Key {
                key: k,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: mods,
            })
            .to_vec()
    }

    #[test]
    fn several_rows_are_selected_and_changed_together() {
        let mut app = with_dump();
        for l in ["wave clear", "add wave /t/clk", "add wave /t/cnt"] {
            app.exec(l);
        }
        let (clk, cnt) = (0usize, 1usize);
        app.select_row(clk);
        app.toggle_row(cnt);
        assert_eq!(app.sel.len(), 2);
        let sigs = app.menu_targets(cnt);
        assert_eq!(
            sigs.len(),
            2,
            "a menu on a selected row acts on all selected rows"
        );
        assert_eq!(app.menu_targets(7), Vec::<usize>::new(), "no such row");
        app.select_range(clk); // anchor was cnt: the range is cnt..=clk
        assert_eq!(app.sel.len(), 2);
        // Delete removes every selected row.
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        frame(&ctx, &mut app, key_event(Key::Delete, Modifiers::NONE));
        assert!(app.view.rows.is_empty(), "{:?}", app.view.rows);
    }

    #[test]
    fn undo_and_redo_step_through_edits() {
        let mut app = with_dump();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let start = app.view.rows.clone();
        app.exec("wave clear");
        frame(&ctx, &mut app, vec![]);
        app.exec("add wave -color red /t/cnt");
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.view.rows.len(), 1);
        let ctrl = Modifiers::COMMAND;
        frame(&ctx, &mut app, key_event(Key::Z, ctrl));
        assert!(
            app.view.rows.is_empty() && app.view.color.is_empty(),
            "undo: back to the cleared window"
        );
        frame(&ctx, &mut app, key_event(Key::Z, ctrl));
        assert_eq!(app.view.rows, start, "undo again: back to the start");
        frame(&ctx, &mut app, key_event(Key::Z, ctrl | Modifiers::SHIFT));
        assert!(app.view.rows.is_empty(), "Ctrl+Shift+Z redoes");
        frame(&ctx, &mut app, key_event(Key::Y, ctrl));
        assert_eq!(app.view.rows.len(), 1, "Ctrl+Y redoes");
        // Folding a group is not an edit.
        let n = app.undo.len();
        app.view.collapsed.insert("g".into());
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.undo.len(), n);
    }

    #[test]
    fn names_snap_and_cursors() {
        let mut app = with_dump();
        app.exec("wave names full");
        assert_eq!(app.view.name_mode, view::NameMode::Full);
        assert!(app.export_do(false).contains("wave names full"));
        app.exec("wave names bogus");
        assert!(app.log.last().unwrap().starts_with("error"));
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
        }
        assert_eq!(app.snap_time(35.2), 35, "snaps to the change at 35");
        assert_eq!(app.snap_time(30.0), 30, "nothing close: stays");
        app.exec("wave cursor add 20ns");
        app.exec("wave cursor add 40ns");
        assert_eq!(
            app.extra,
            vec![("Cursor 2".to_string(), 20), ("Cursor 3".to_string(), 40)]
        );
        assert!(app.export_do(true).contains("wave cursor add 20ns"));
        app.exec("wave cursor delete 2"); // `2`, `C2` and `Cursor 2` all work
        app.exec("wave cursor add 50ns");
        assert_eq!(
            app.extra.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(),
            ["Cursor 3", "Cursor 2"],
            "the smallest free number is reused"
        );
        app.exec("wave cursor delete {Cursor 3}");
        assert_eq!(app.extra.len(), 1);
        app.exec("wave cursor delete all");
        assert!(app.extra.is_empty());
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]); // draws without extra cursors
        }
    }

    #[test]
    fn a_defined_radix_names_values() {
        let mut app = with_dump();
        app.exec("radix define st 0 IDLE 3 BUSY");
        app.exec("radix st /t/cnt");
        app.exec("wave cursor 25ns"); // cnt is 3 here
        app.exec("examine /t/cnt");
        assert!(
            app.log.iter().any(|l| l == "t.cnt = BUSY"),
            "examine uses the signal's radix: {:?}",
            app.log
        );
        let cnt = app
            .wave
            .signals
            .iter()
            .position(|s| s.name == "cnt")
            .unwrap();
        assert_eq!(app.view.format(app.radix_of(cnt), b"00000011"), "BUSY");
        assert_eq!(app.view.format(app.radix_of(cnt), b"00000000"), "IDLE");
        app.exec("radix nosuch /t/cnt");
        assert!(app.log.last().unwrap().starts_with("error"));
        let text = app.export_do(false);
        assert!(
            text.contains("radix define {st} 0 {IDLE} 3 {BUSY}") && text.contains("-radix {st}"),
            "{text}"
        );
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.err.is_empty());
    }

    #[test]
    fn messages_become_markers_and_can_be_jumped_to() {
        let mut app = with_dump();
        let (tx, rx) = std::sync::mpsc::channel();
        app.msg_rx = Some(rx);
        let raw = |t, uvm, sev| msgs::Raw {
            t,
            uvm,
            sev,
            scope: "s".into(),
            text: format!("m{t}"),
            loc: String::new(),
        };
        tx.send(raw(60, false, msgs::Sev::Error)).unwrap();
        tx.send(raw(20, true, msgs::Sev::Warning)).unwrap(); // out of order: kept sorted
        tx.send(raw(40, false, msgs::Sev::Info)).unwrap();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert_eq!(
            app.msgs.iter().map(|m| m.t).collect::<Vec<_>>(),
            [20, 40, 60]
        );
        assert_eq!(app.visible_msgs().len(), 2, "info is hidden by default");
        app.cursor = Some(0);
        app.jump_message(true);
        assert_eq!(app.cursor, Some(20));
        app.jump_message(true);
        assert_eq!(app.cursor, Some(60), "skips the hidden info message");
        app.jump_message(true);
        assert!(app.log.last().unwrap().contains("no more"));
        app.jump_message(false);
        assert_eq!(app.cursor, Some(20));
        // UVM times in ns on a dump in ps are converted to ticks.
        app.log_unit = Some(-9);
        app.wave.timescale_exp = -12;
        tx.send(raw(7, true, msgs::Sev::Error)).unwrap();
        frame(&ctx, &mut app, vec![]);
        assert!(app.msgs.iter().any(|m| m.t == 7000), "{:?}", app.msgs);
        app.show_msgs = true;
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]); // draws the pane and the markers
        }
        assert!(app.err.is_empty());
    }

    /// Zoomed far out, a fast clock is a solid bar in the signal's colour (green, or the
    /// colour the user chose), never a differently coloured mark.
    #[test]
    fn a_dense_signal_keeps_its_colour_when_zoomed_out() {
        let mut app = App::new(crate::testutil::dense_dump(), None).unwrap();
        for l in [
            "wave clear",
            "add wave /t/clk",
            "add wave -color #3070ff /t/cnt",
        ] {
            app.exec(l);
        }
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        // The whole run is in view: 20000 ticks over a few hundred pixels.
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| app.show(ui));
        let fills: Vec<Color32> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r) => Some(r.fill),
                _ => None,
            })
            .collect();
        assert!(
            !fills.contains(&Color32::from_rgb(200, 160, 60)),
            "the old orange block is gone"
        );
        assert!(
            fills.contains(&Color32::from_rgb(90, 220, 110)),
            "the clock bar is green"
        );
    }

    #[test]
    fn the_a_key_adds_a_cursor_and_the_stack_draws() {
        let mut app = with_dump();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        app.cursor = Some(35);
        frame(&ctx, &mut app, key_event(Key::A, Modifiers::NONE)); // no pointer over the waveform
        assert_eq!(
            app.extra,
            vec![("Cursor 2".to_string(), 35)],
            "a copies the cursor"
        );
        app.marker = Some(10);
        let out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
                ..Default::default()
            },
            |ui| app.show(ui),
        );
        let text: String = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|");
        for want in ["Now", "Cursor 1", "Marker", "Cursor 2"] {
            assert!(text.contains(want), "the stack shows {want}: {text}");
        }
    }

    #[test]
    fn the_simulations_output_lands_in_the_transcript() {
        let mut app = with_dump();
        let (tx, rx) = std::sync::mpsc::channel();
        app.log_rx = Some(rx);
        for l in ["UVM_ERROR x.sv(1) @ 5: top [ID] boom", "plain line"] {
            tx.send(l.to_string()).unwrap();
        }
        let ctx = egui::Context::default();
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(
            app.log.iter().any(|l| l.contains("boom")) && app.log.iter().any(|l| l == "plain line")
        );
        assert_eq!(
            transcript_color("UVM_ERROR a"),
            Some(sev_color(msgs::Sev::Error))
        );
        assert_eq!(
            transcript_color("** Warning: w"),
            Some(sev_color(msgs::Sev::Warning))
        );
        assert_eq!(transcript_color("plain"), None);
    }

    /// A plain click on the first signal row of the waveform at time `t`.
    fn click_wave_at(ctx: &egui::Context, app: &mut App, t: f64) {
        let x = app.wave_left + ((t - app.t0) / app.per_px) as f32;
        let pos = Pos2::new(x, 62.0);
        let btn = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(ctx, app, vec![Event::PointerMoved(pos)]);
        frame(ctx, app, vec![btn(true)]);
        frame(ctx, app, vec![btn(false)]);
        frame(ctx, app, vec![]);
    }

    fn cursors_app() -> (egui::Context, App) {
        let mut app = with_dump();
        app.snap = false; // exact times
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        app.cursor = Some(20);
        app.exec("wave cursor add 80ns"); // Cursor 2
        (ctx, app)
    }

    #[test]
    fn a_click_moves_the_closest_cursor() {
        let (ctx, mut app) = cursors_app();
        click_wave_at(&ctx, &mut app, 75.0);
        assert_eq!(
            app.extra[0].1.abs_diff(75) <= 1,
            true,
            "Cursor 2 was closer: {:?}",
            app.extra
        );
        assert_eq!(app.cursor, Some(20));
        click_wave_at(&ctx, &mut app, 30.0);
        assert!(
            app.cursor.unwrap().abs_diff(30) <= 1,
            "Cursor 1 was closer: {:?}",
            app.cursor
        );
    }

    #[test]
    fn a_locked_cursor_stays_and_the_next_one_moves() {
        let (ctx, mut app) = cursors_app();
        app.exec("wave cursor lock 2");
        click_wave_at(&ctx, &mut app, 75.0);
        assert_eq!(app.extra[0].1, 80, "locked: not moved");
        assert!(
            app.cursor.unwrap().abs_diff(75) <= 1,
            "the closest unlocked cursor moved: {:?}",
            app.cursor
        );
        app.exec("wave cursor lock all");
        let before = (app.cursor, app.extra[0].1);
        click_wave_at(&ctx, &mut app, 50.0);
        assert_eq!((app.cursor, app.extra[0].1), before);
        assert!(
            app.log.iter().any(|l| l.contains("all cursors are locked")),
            "{:?}",
            app.log
        );
        // Tab does not move a locked cursor either.
        app.exec("wave cursor unlock 2");
        app.exec("wave cursor select 1");
        let cnt = app
            .wave
            .signals
            .iter()
            .position(|s| s.name == "cnt")
            .unwrap();
        app.selected = Some(cnt);
        app.step_change(true, None);
        assert!(
            app.log.last().unwrap().contains("Cursor 1 is locked"),
            "{:?}",
            app.log.last()
        );
        // The lock is saved with the window, and goes when its cursor does.
        assert!(app.export_do(true).contains("wave cursor lock {Cursor 1}"));
        app.exec("wave cursor delete 2");
        app.exec("wave cursor lock 2");
        assert!(app.log.last().unwrap().starts_with("error"));
    }

    #[test]
    fn a_selected_cursor_takes_the_clicks() {
        let (ctx, mut app) = cursors_app();
        app.exec("wave cursor select 1");
        click_wave_at(&ctx, &mut app, 85.0); // right on Cursor 2, but Cursor 1 is chosen
        assert!(app.cursor.unwrap().abs_diff(85) <= 1, "{:?}", app.cursor);
        assert_eq!(app.extra[0].1, 80);
        app.exec("wave cursor select none");
        click_wave_at(&ctx, &mut app, 82.0); // back to the closest: Cursor 2
        assert!(app.extra[0].1.abs_diff(82) <= 1, "{:?}", app.extra);
        app.exec("wave cursor select 9");
        assert!(app.log.last().unwrap().starts_with("error"));
        assert_eq!(App::cursor_key("2"), "Cursor 2");
        assert_eq!(App::cursor_key("C3"), "Cursor 3");
        assert_eq!(App::cursor_key("marker"), "Marker");
        // Tab moves the selected cursor, not Cursor 1.
        app.exec("wave cursor select 2");
        let cnt = app
            .wave
            .signals
            .iter()
            .position(|s| s.name == "cnt")
            .unwrap();
        app.selected = Some(cnt);
        let c1 = app.cursor;
        app.step_change(false, None);
        assert_eq!(app.cursor, c1);
        assert!(app.extra[0].1 < 82);
    }

    #[test]
    fn typed_cursor_times_use_the_unit_shown() {
        let mut app = with_dump();
        assert_eq!(app.parse_cursor_time("45"), Ok(45)); // a bare number: ns, as shown
        assert_eq!(app.parse_cursor_time(" 1.5 "), Ok(2)); // rounds to a whole tick
        assert_eq!(app.parse_cursor_time("2us"), Ok(2000));
        assert!(app.parse_cursor_time("abc").is_err());
        assert!(app.parse_cursor_time("").is_err());
        app.wave.timescale_exp = -12; // a dump in ps, shown in ps
        assert_eq!(app.parse_cursor_time("5000"), Ok(5000));
        assert_eq!(app.parse_cursor_time("5ns"), Ok(5000));
        app.wave.timescale_exp = -10; // 100 ps ticks, shown in ps
        assert_eq!(app.wave.display_unit_exp(), -12);
        assert_eq!(
            app.parse_cursor_time("500"),
            Ok(5),
            "500 ps is 5 ticks of 100 ps"
        );
    }

    /// Click a cursor's time, type a number, press Enter: the cursor jumps there.
    #[test]
    fn typing_a_time_into_the_table_moves_the_cursor() {
        let (ctx, mut app) = cursors_app();
        app.edit_time = Some(EditTime {
            key: "Cursor 2".into(),
            text: "80".into(),
            fresh: true,
        });
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]); // the field takes focus and selects its text
        }
        frame(&ctx, &mut app, vec![Event::Text("45".into())]);
        frame(&ctx, &mut app, key_event(Key::Enter, Modifiers::NONE));
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.extra[0].1, 45, "{:?} {:?}", app.extra, app.log);
        assert!(app.edit_time.is_none(), "the field closes after Enter");
        // A locked cursor does not jump.
        app.exec("wave cursor lock 2");
        app.edit_time = Some(EditTime {
            key: "Cursor 2".into(),
            text: "10".into(),
            fresh: true,
        });
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        frame(&ctx, &mut app, vec![Event::Text("70".into())]);
        frame(&ctx, &mut app, key_event(Key::Enter, Modifiers::NONE));
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.extra[0].1, 45);
        assert!(
            app.log.iter().any(|l| l.contains("Cursor 2 is locked")),
            "{:?}",
            app.log
        );
        // Escape cancels without moving anything.
        app.exec("wave cursor unlock 2");
        app.edit_time = Some(EditTime {
            key: "Cursor 2".into(),
            text: "10".into(),
            fresh: true,
        });
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        frame(&ctx, &mut app, vec![Event::Text("99".into())]);
        frame(&ctx, &mut app, key_event(Key::Escape, Modifiers::NONE));
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.extra[0].1, 45);
        assert!(app.edit_time.is_none());
    }

    fn shape_text(out: &egui::FullOutput) -> String {
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    fn frame_out(ctx: &egui::Context, app: &mut App) -> egui::FullOutput {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| app.show(ui))
    }

    #[test]
    fn zoom_history_and_bookmarks() {
        let (ctx, mut app) = cursors_app();
        let start = (app.t0, app.per_px);
        app.exec("wave zoom range 10ns 50ns");
        let zoomed = (app.t0, app.per_px);
        assert_ne!(start, zoomed);
        app.exec("wave zoom last");
        assert_eq!((app.t0, app.per_px), start, "back to before");
        app.exec("wave zoom next");
        assert_eq!((app.t0, app.per_px), zoomed, "and forward again");
        // Alt+Left goes back too.
        frame(&ctx, &mut app, key_event(Key::ArrowLeft, Modifiers::ALT));
        assert_eq!((app.t0, app.per_px), start);
        // Bookmarks keep a view and the cursor.
        app.exec("wave zoom range 20ns 40ns");
        app.cursor = Some(33);
        app.exec("wave bookmark add here");
        let saved = (app.t0, app.per_px);
        app.exec("wave zoom range 60ns 90ns");
        app.cursor = Some(70);
        app.exec("wave bookmark goto here");
        assert_eq!((app.t0, app.per_px), saved);
        assert_eq!(app.cursor, Some(33));
        app.exec("wave bookmark list");
        assert!(
            app.log.last().unwrap().starts_with("here: 20ns"),
            "{:?}",
            app.log.last()
        );
        let text = app.export_do(true);
        assert!(text.contains("wave bookmark set {here} 20ns"), "{text}");
        app.exec("wave bookmark delete here");
        assert!(app.bookmarks.is_empty());
        app.exec("wave bookmark goto here");
        assert!(app.log.last().unwrap().starts_with("error"));
        // Setting one from a script gives the same view.
        app.exec("wave bookmark set s2 5ns 25ns 12ns");
        assert_eq!(app.bookmarks[0].cursor, Some(12));
    }

    #[test]
    fn time_unit_grid_scale_and_counts() {
        let (ctx, mut app) = cursors_app();
        assert_eq!(app.wave.time_label(35), "35ns");
        app.exec("wave timeunit ps");
        assert_eq!(app.wave.time_label(35), "35000ps");
        assert_eq!(
            app.parse_cursor_time("35000"),
            Ok(35),
            "a bare number follows the unit shown: 35000 ps is 35 ticks"
        );
        assert!(app.export_do(false).contains("wave timeunit ps"));
        app.exec("wave timeunit us");
        assert_eq!(app.wave.time_label(35), "0.035us");
        app.exec("wave timeunit auto");
        assert_eq!(app.wave.time_label(35), "35ns");
        app.exec("wave timeunit parsec");
        assert!(app.log.last().unwrap().starts_with("error"));
        app.exec("wave grid 10ns");
        assert_eq!(app.grid, Some(10));
        assert!(app.export_do(false).contains("wave grid 10ns"));
        frame(&ctx, &mut app, vec![]); // draws with a fixed grid
        app.exec("wave grid auto");
        assert_eq!(app.grid, None);
        app.exec("wave scale 1.5");
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, vec![]); // egui applies a new zoom factor on the next pass
        assert_eq!(ctx.zoom_factor(), 1.5);
        app.exec("wave scale 9");
        assert!(app.log.last().unwrap().starts_with("error"));
        // Transition counts show next to the names.
        app.exec("wave clear");
        app.exec("add wave /t/clk");
        app.exec("wave counts on");
        let out = frame_out(&ctx, &mut app);
        let text = shape_text(&out);
        assert!(
            text.contains("clk = 0  ("),
            "a count after the name: {text}"
        );
        assert!(app.export_do(false).contains("wave counts on"));
    }

    #[test]
    fn virtual_signals_are_computed_from_other_signals() {
        let (ctx, mut app) = cursors_app();
        for l in [
            "wave clear",
            "add wave /t/cnt",
            "wave virtual big {/t/cnt > 3}",
            "wave virtual twice {/t/cnt + /t/cnt}",
            "wave virtual low {/t/cnt[1:0]}",
        ] {
            app.exec(l);
        }
        assert!(
            app.log.iter().all(|l| !l.starts_with("error")),
            "{:?}",
            app.log
        );
        let idx = |n: &str| {
            app.wave
                .signals
                .iter()
                .position(|s| s.path == format!("virtual.{n}"))
                .unwrap()
        };
        let (big, twice, low) = (idx("big"), idx("twice"), idx("low"));
        assert_eq!(
            (
                app.wave.signals[big].width,
                app.wave.signals[twice].width,
                app.wave.signals[low].width
            ),
            (1, 8, 2)
        );
        let ch = app.wave.changes(big).unwrap().clone();
        assert_eq!(ch.first().map(|c| c.1.clone()), Some(b"0".to_vec()));
        assert_eq!(
            ch.iter().find(|c| c.1 == b"1").map(|c| c.0),
            Some(35),
            "cnt reaches 4 at 35ns: {ch:?}"
        );
        let tw = app.wave.changes(twice).unwrap().clone();
        assert!(
            tw.iter().any(|c| c.0 == 25 && c.1 == b"00000110"),
            "cnt=3 at 25ns doubles to 6: {tw:?}"
        );
        assert_eq!(app.view.rows.len(), 4, "each virtual signal got a row");
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]); // draws them like any signal
        }
        assert!(app.err.is_empty(), "{}", app.err);
        let text = app.export_do(false);
        assert!(
            text.contains("wave defvirtual {big} {/t/cnt > 3}")
                && text.contains("add wave -noupdate /virtual/big"),
            "{text}"
        );
        // A bad expression is an error and adds nothing.
        let n = app.view.rows.len();
        app.exec("wave virtual bad {/t/nosuch + 1}");
        app.exec("wave virtual bad2 {/t/cnt +}");
        assert!(app.log.iter().filter(|l| l.starts_with("error")).count() >= 2);
        assert_eq!(app.view.rows.len(), n);
        // Reloading the dump keeps them, with their rows.
        let before = app.view.rows.len();
        app.reload();
        assert_eq!(app.view.rows.len(), before, "{:?}", app.log);
        assert!(app.wave.signals.iter().any(|s| s.path == "virtual.big"));
        // And a loaded layout rebuilds them.
        app.exec("wave unvirtual big");
        assert!(app.virts.iter().all(|v| v.name != "big"));
        assert_eq!(app.view.rows.len(), before - 1);
    }

    #[test]
    fn a_bus_expands_into_its_bits() {
        let (_ctx, mut app) = cursors_app();
        app.exec("wave clear");
        app.exec("wave expand /t/cnt");
        assert!(
            app.log.iter().all(|l| !l.starts_with("error")),
            "{:?}",
            app.log
        );
        assert_eq!(app.view.rows.len(), 8);
        let names: Vec<String> = app
            .view
            .rows
            .iter()
            .filter_map(|r| {
                if let Row::Sig(i) = r {
                    Some(app.wave.signals[*i].name.clone())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(names.first().map(String::as_str), Some("cnt[7]"));
        assert_eq!(names.last().map(String::as_str), Some("cnt[0]"));
        let b0 = app
            .wave
            .signals
            .iter()
            .position(|s| s.name == "cnt[0]")
            .unwrap();
        let ch = app.wave.changes(b0).unwrap();
        assert!(
            ch.iter().any(|c| c.0 == 5 && c.1 == b"1"),
            "bit 0 is 1 when cnt = 1 at 5ns: {ch:?}"
        );
        let g = app.view.group.get(&b0).cloned();
        assert_eq!(g.as_deref(), Some("cnt"), "grouped under the bus name");
        app.exec("wave expand /t/clk");
        assert!(
            app.log.last().unwrap().starts_with("error"),
            "one bit is not a bus"
        );
    }

    #[test]
    fn event_range_and_format_commands() {
        let (ctx, mut app) = cursors_app();
        for l in [
            "wave clear",
            "add wave /t/cnt",
            "add wave /t/clk",
            "wave format /t/clk event",
            "wave format /t/cnt analog-step",
            "wave range /t/cnt 0 255",
        ] {
            app.exec(l);
        }
        let cnt = app
            .wave
            .signals
            .iter()
            .position(|s| s.name == "cnt")
            .unwrap();
        let clk = app
            .wave
            .signals
            .iter()
            .position(|s| s.name == "clk")
            .unwrap();
        assert!(app.view.event.contains(&clk) && app.view.analog.contains(&cnt));
        assert_eq!(app.view.range.get(&cnt), Some(&(0.0, 255.0)));
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]); // draws the event ticks and the fixed analog scale
        }
        assert!(app.err.is_empty());
        let text = app.export_do(false);
        assert!(
            text.contains("-format event") && text.contains("wave range /t/cnt 0 255"),
            "{text}"
        );
        app.exec("wave format /t/clk literal");
        app.exec("wave range /t/cnt auto");
        assert!(app.view.event.is_empty() && app.view.range.is_empty());
        app.exec("wave range /t/cnt 5 1");
        assert!(app.log.last().unwrap().starts_with("error"));
        app.exec("wave format /t/cnt wiggly");
        assert!(app.log.last().unwrap().starts_with("error"));
    }

    #[test]
    fn variables_and_aliases_in_the_console() {
        let (_ctx, mut app) = cursors_app();
        for l in [
            "wave clear",
            "set sig /t/cnt",
            "alias red add wave -color red",
            "red $sig",
        ] {
            app.exec(l);
        }
        assert!(
            app.log.iter().all(|l| !l.starts_with("error")),
            "{:?}",
            app.log
        );
        let cnt = app
            .wave
            .signals
            .iter()
            .position(|s| s.name == "cnt")
            .unwrap();
        assert_eq!(app.view.rows, vec![Row::Sig(cnt)]);
        assert_eq!(app.view.color.get(&cnt), Some(&[235, 90, 90]));
        app.exec("set");
        assert!(app.log.iter().any(|l| l == "sig = /t/cnt"));
        app.exec("echo $nope");
        assert!(app.log.last().unwrap().contains("unknown variable"));
    }

    #[test]
    fn a_dropped_signal_goes_where_it_was_dropped() {
        let (_ctx, mut app) = cursors_app();
        for l in ["wave clear", "add wave /t/clk", "add wave /t/cnt"] {
            app.exec(l);
        }
        let (clk, cnt) = (0usize, 1usize);
        assert_eq!(app.view.rows, vec![Row::Sig(clk), Row::Sig(cnt)]);
        app.view.rows.remove(1); // cnt is not shown now
        app.drop_signal(cnt, 0);
        assert_eq!(
            app.view.rows,
            vec![Row::Sig(cnt), Row::Sig(clk)],
            "inserted before row 0"
        );
        app.drop_signal(cnt, 2); // already shown: moved after the last row
        assert_eq!(app.view.rows, vec![Row::Sig(clk), Row::Sig(cnt)]);
        app.drop_signal(clk, 99);
        assert_eq!(app.view.rows.len(), 2);
    }

    #[test]
    fn dragging_a_cursor_line_moves_it_and_the_table_shows_the_frequency() {
        let (ctx, mut app) = cursors_app();
        // The Difference row measures the gap between Cursor 1 (20ns) and Cursor 2 (80ns).
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert!(
            text.contains("Difference") && text.contains("60ns"),
            "the gap as a time: {text}"
        );
        assert!(!text.contains("MHz"), "{text}");
        app.exec("wave delta freq");
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert!(text.contains("16.667MHz"), "or as a frequency: {text}");
        assert!(app.export_do(true).contains("wave delta freq"));
        app.exec("wave delta bogus");
        assert!(app.log.last().unwrap().starts_with("error"));
        app.exec("wave delta time");
        let x_of = |app: &App, t: f64| app.wave_left + ((t - app.t0) / app.per_px) as f32;
        let (x0, x1) = (x_of(&app, 80.0), x_of(&app, 60.0));
        let at = |x: f32| Pos2::new(x, 62.0);
        let btn = |x: f32, pressed| Event::PointerButton {
            pos: at(x),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        app.snap = false;
        frame(&ctx, &mut app, vec![Event::PointerMoved(at(x0))]);
        frame(&ctx, &mut app, vec![btn(x0, true)]);
        frame(
            &ctx,
            &mut app,
            vec![Event::PointerMoved(at((x0 + x1) / 2.0))],
        );
        frame(&ctx, &mut app, vec![Event::PointerMoved(at(x1))]);
        frame(&ctx, &mut app, vec![btn(x1, false)]);
        frame(&ctx, &mut app, vec![]);
        assert!(
            app.extra[0].1.abs_diff(60) <= 1,
            "Cursor 2 followed the mouse: {:?}",
            app.extra
        );
        assert_eq!(app.cursor, Some(20));
        assert!(app.drag_cursor.is_none());
        // A locked cursor cannot be dragged.
        app.exec("wave cursor lock 2");
        let (y0, y1) = (x_of(&app, app.extra[0].1 as f64), x_of(&app, 30.0));
        frame(&ctx, &mut app, vec![Event::PointerMoved(at(y0))]);
        frame(&ctx, &mut app, vec![btn(y0, true)]);
        frame(&ctx, &mut app, vec![Event::PointerMoved(at(y1))]);
        frame(&ctx, &mut app, vec![btn(y1, false)]);
        assert!(app.extra[0].1.abs_diff(60) <= 1, "{:?}", app.extra);
    }

    #[test]
    fn a_layout_with_virtual_signals_comes_back() {
        let p = crate::testutil::dump();
        let file = std::env::temp_dir().join(format!("xezim_wave_virt_{}.do", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut a = App::new(p.clone(), None).unwrap();
        for l in [
            "wave clear",
            "add wave -color orange /t/clk",
            "wave virtual hi {/t/cnt >= 4}",
            "wave expand /t/cnt",
            "wave format /t/clk event",
        ] {
            a.exec(l);
        }
        assert!(a.log.iter().all(|l| !l.starts_with("error")), "{:?}", a.log);
        a.layout = Some(file.clone());
        a.save_layout();
        let mut b = App::new(p, None).unwrap();
        b.layout = Some(file.clone());
        b.queue_layout();
        b.pump();
        assert!(b.log.iter().all(|l| !l.starts_with("error")), "{:?}", b.log);
        let paths = |app: &App| -> Vec<String> {
            app.view
                .rows
                .iter()
                .filter_map(|r| {
                    if let Row::Sig(i) = r {
                        Some(app.wave.signals[*i].path.clone())
                    } else {
                        None
                    }
                })
                .collect()
        };
        assert_eq!(paths(&a), paths(&b));
        assert!(paths(&b).iter().any(|p| p == "virtual.hi") && paths(&b).len() == 10);
        let _ = std::fs::remove_file(&file);
    }

    /// Tab in the console completes a command, then a signal path.
    #[test]
    fn tab_completes_in_the_console() {
        let mut app = with_dump();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        // Click the console's input line (the bottom of the window), then type and press Tab.
        let pos = Pos2::new(500.0, 688.0);
        let btn = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![Event::PointerMoved(pos)]);
        frame(&ctx, &mut app, vec![btn(true)]);
        frame(&ctx, &mut app, vec![btn(false)]);
        frame(&ctx, &mut app, vec![Event::Text("add wave /t/cl".into())]);
        frame(&ctx, &mut app, vec![]);
        frame(&ctx, &mut app, key_event(Key::Tab, Modifiers::NONE));
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.input, "add wave /t/clk", "{:?}", app.input);
    }

    #[test]
    fn the_difference_row_has_a_span_per_gap_and_a_click_switches_it() {
        let (ctx, mut app) = cursors_app();
        app.exec("wave cursor add 50ns"); // cursors at 20, 50, 80
        for _ in 0..40 {
            frame(&ctx, &mut app, vec![]); // the table animates open; let it settle
        }
        let out = frame_out(&ctx, &mut app);
        let text = shape_text(&out);
        assert_eq!(text.matches("30ns").count(), 2, "two gaps of 30ns: {text}");
        // Click the row: find where its name was drawn.
        let y = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == "Difference" => Some(t.pos.y + 6.0),
                _ => None,
            })
            .expect("a Difference row");
        let pos = Pos2::new(app.wave_left + 40.0, y);
        let btn = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![Event::PointerMoved(pos)]);
        frame(&ctx, &mut app, vec![btn(true)]);
        frame(&ctx, &mut app, vec![btn(false)]);
        assert!(app.delta_freq, "the click switched to frequencies");
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert_eq!(text.matches("33.333MHz").count(), 2, "{text}");
        // With a single cursor there is nothing to measure.
        app.exec("wave cursor delete all");
        app.marker = None;
        assert!(!shape_text(&frame_out(&ctx, &mut app)).contains("Difference"));
    }

    fn panel_height(ctx: &egui::Context, id: &str) -> Option<f32> {
        egui::containers::panel::PanelState::load(ctx, egui::Id::new(id))
            .map(|s| s.outer_rect.height())
    }

    /// The transcript can be resized by dragging its top edge, and stays that size.
    #[test]
    fn the_transcript_keeps_the_size_it_was_dragged_to() {
        let mut app = with_dump();
        for k in 0..60 {
            app.log.push(format!("line {k}"));
        }
        let ctx = egui::Context::default();
        for _ in 0..40 {
            frame(&ctx, &mut app, vec![]);
        }
        let h0 = panel_height(&ctx, "console").expect("the console panel has a saved size");
        let top = 700.0 - h0;
        let at = |y: f32| Pos2::new(500.0, y);
        let btn = |y: f32, pressed| Event::PointerButton {
            pos: at(y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut app, vec![Event::PointerMoved(at(top))]);
        frame(&ctx, &mut app, vec![btn(top, true)]);
        for k in 1..=5 {
            frame(
                &ctx,
                &mut app,
                vec![Event::PointerMoved(at(top - 20.0 * k as f32))],
            );
        }
        frame(&ctx, &mut app, vec![btn(top - 100.0, false)]);
        let dragged = panel_height(&ctx, "console").unwrap();
        for _ in 0..40 {
            frame(&ctx, &mut app, vec![]);
        }
        let later = panel_height(&ctx, "console").unwrap();
        assert!(
            dragged > h0 + 50.0,
            "dragging the edge grew it: {h0} -> {dragged}"
        );
        assert!(
            (later - dragged).abs() < 2.0,
            "and it stayed: {dragged} -> {later}"
        );
    }

    #[test]
    fn the_tree_shows_a_design_unit_column() {
        let p = crate::testutil::units_dump();
        let mut app = App::new(p, None).unwrap();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let text = shape_text(&frame_out(&ctx, &mut app));
        for want in ["Instance", "Design unit", "tb", "u1", "u2", "leaf"] {
            assert!(text.contains(want), "the tree shows {want}: {text}");
        }
        assert_eq!(text.matches("leaf").count(), 2, "one per instance");
        // A dump that names no design units (made by an older xezim) has no such column.
        // (Wave::has_units is what decides; it is checked on a bare Wave in model.rs.)
        app.has_units = false;
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert!(
            !text.contains("Design unit") && !text.contains("Instance"),
            "{text}"
        );
    }

    /// Right-click the name in the names column whose text starts with `name`, then click
    /// the menu item `item`. Panics when either is not on screen.
    fn menu_click(ctx: &egui::Context, app: &mut App, name: &str, item: &str) {
        for _ in 0..30 {
            frame(ctx, app, vec![]); // let the panels settle
        }
        let out = frame_out(ctx, app);
        let left = app.wave_left;
        let y = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t)
                    if t.galley.text().starts_with(name) && t.pos.x > 260.0 && t.pos.x < left =>
                {
                    Some(t.pos.y + 6.0)
                }
                _ => None,
            })
            .unwrap_or_else(|| {
                panic!(
                    "no name starting with '{name}' on screen: {}",
                    shape_text(&out)
                )
            });
        let pos = Pos2::new(left - 60.0, y);
        let btn = |p: Pos2, b: egui::PointerButton, pressed| Event::PointerButton {
            pos: p,
            button: b,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(ctx, app, vec![Event::PointerMoved(pos)]);
        frame(
            ctx,
            app,
            vec![btn(pos, egui::PointerButton::Secondary, true)],
        );
        frame(
            ctx,
            app,
            vec![btn(pos, egui::PointerButton::Secondary, false)],
        );
        for _ in 0..4 {
            frame(ctx, app, vec![]);
        }
        let out = frame_out(ctx, app);
        let at = out
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == item => {
                    Some(t.pos + Vec2::new(10.0, 6.0))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the menu has no '{item}': {}", shape_text(&out)));
        frame(ctx, app, vec![Event::PointerMoved(at)]);
        frame(ctx, app, vec![btn(at, egui::PointerButton::Primary, true)]);
        frame(ctx, app, vec![btn(at, egui::PointerButton::Primary, false)]);
        for _ in 0..3 {
            frame(ctx, app, vec![]);
        }
    }

    fn two_signal_app() -> (egui::Context, App) {
        let mut app = with_dump();
        for l in ["wave clear", "add wave /t/clk", "add wave /t/cnt"] {
            app.exec(l);
        }
        (egui::Context::default(), app)
    }

    /// Removing the LAST row from the menu used to index a row that was already gone
    /// (the draw loop worked from a list built before the menu ran) and panic.
    #[test]
    fn removing_the_last_row_from_the_menu_does_not_crash() {
        let (ctx, mut app) = two_signal_app();
        menu_click(&ctx, &mut app, "cnt", "Remove from window");
        assert_eq!(app.view.rows, vec![Row::Sig(0)], "cnt is gone, clk stays");
        menu_click(&ctx, &mut app, "clk", "Remove from window");
        assert!(app.view.rows.is_empty());
    }

    #[test]
    fn the_divider_and_group_menus_work_and_do_not_crash() {
        let (ctx, mut app) = two_signal_app();
        // A divider as the last row, removed from its menu.
        app.exec("add wave -divider {sections}");
        assert_eq!(app.view.rows.len(), 3);
        menu_click(&ctx, &mut app, "sections", "Remove divider");
        assert_eq!(app.view.rows.len(), 2, "{:?}", app.view.rows);
        // Insert a divider above a signal.
        menu_click(&ctx, &mut app, "cnt", "Insert divider above");
        assert!(
            matches!(app.view.rows[1], Row::Div(_)) && app.view.rows.len() == 3,
            "{:?}",
            app.view.rows
        );
        // A group that is the whole tail of the window, removed from its header.
        app.exec("wave clear");
        app.exec("add wave /t/clk");
        app.exec("add wave -group Bus /t/cnt");
        menu_click(&ctx, &mut app, "Bus", "Remove group from window");
        assert_eq!(app.view.rows, vec![Row::Sig(0)], "{:?}", app.view.rows);
        // And ungroup / rename keep the signals.
        app.exec("add wave -group Bus /t/cnt");
        menu_click(&ctx, &mut app, "Bus", "Ungroup");
        assert_eq!(app.view.rows.len(), 2);
        assert!(app.view.group.is_empty());
    }

    #[test]
    fn the_signal_menu_expands_bits_and_toggles_counts() {
        let (ctx, mut app) = two_signal_app();
        menu_click(&ctx, &mut app, "cnt", "Expand bits");
        assert_eq!(
            app.view.rows.len(),
            2 + 8,
            "eight bit rows beside clk and cnt: {:?}",
            app.view.rows
        );
        assert!(app.wave.signals.iter().any(|s| s.path == "virtual.cnt[0]"));
        assert!(!app.view.counts);
        menu_click(&ctx, &mut app, "clk", "transition counts");
        assert!(app.view.counts);
    }

    /// A noisy run keeps only the newest messages, and the pane draws only what is on screen.
    #[test]
    fn many_messages_are_capped_and_the_pane_stays_cheap() {
        let mut app = with_dump();
        let (tx, rx) = std::sync::mpsc::channel();
        app.msg_rx = Some(rx);
        let n = MAX_MSGS + MAX_MSGS / 2;
        for t in 0..n as u64 {
            tx.send(msgs::Raw {
                t,
                uvm: false,
                sev: msgs::Sev::Error,
                scope: "s".into(),
                text: format!("m{t}"),
                loc: String::new(),
            })
            .unwrap();
        }
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.msgs.len() <= MAX_MSGS, "{} kept", app.msgs.len());
        assert_eq!(
            app.msgs.last().map(|m| m.t),
            Some(n as u64 - 1),
            "the newest are kept"
        );
        assert!(
            app.msgs.windows(2).all(|w| w[0].t <= w[1].t),
            "still in time order"
        );
        // The FIRST messages are kept (the first failure is the one that matters), the
        // dropping is announced once, and the toolbar says how many were not kept.
        assert_eq!(app.msgs[0].t, 0, "the very first message is kept");
        assert_eq!(
            app.msgs[KEEP_MSGS - 1].t,
            KEEP_MSGS as u64 - 1,
            "and the first {KEEP_MSGS}"
        );
        assert!(app.msgs_dropped > 0);
        assert_eq!(
            app.log
                .iter()
                .filter(|l| l.starts_with("messages: over"))
                .count(),
            1,
            "{:?}",
            app.log
        );
        assert!(shape_text(&frame_out(&ctx, &mut app)).contains("not kept"));
        app.exec("messages clear");
        assert!(app.msgs.is_empty() && app.msgs_dropped == 0);
        for t in 0..10u64 {
            tx.send(msgs::Raw {
                t,
                uvm: false,
                sev: msgs::Sev::Error,
                scope: "s".into(),
                text: format!("m{t}"),
                loc: String::new(),
            })
            .unwrap();
        }
        frame(&ctx, &mut app, vec![]);
        app.show_msgs = true;
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let text = shape_text(&frame_out(&ctx, &mut app));
        let rows = text.matches("ERROR").count();
        assert!(
            rows > 0 && rows < 200,
            "only the visible rows are drawn, not {rows}"
        );
    }

    /// A virtual signal is rebuilt only when one of its sources got new data.
    #[test]
    fn virtual_signals_are_recomputed_only_when_their_sources_grow() {
        let (_ctx, mut app) = two_signal_app();
        app.exec("wave virtual big {/t/cnt > 3}");
        let v = app
            .wave
            .signals
            .iter()
            .position(|s| s.path == "virtual.big")
            .unwrap();
        let ptr = |app: &App| app.wave.cached(v).unwrap().as_ptr();
        let before = ptr(&app);
        app.recompute_virtuals(false);
        assert_eq!(ptr(&app), before, "nothing grew: nothing recomputed");
        app.virts[0].fp += 1; // as if a source had grown since it was computed
        app.recompute_virtuals(false);
        assert_ne!(ptr(&app), before, "a source grew: recomputed");
        let again = ptr(&app);
        app.recompute_virtuals(false);
        assert_eq!(ptr(&app), again, "and not again");
        app.recompute_virtuals(true);
        assert_ne!(
            ptr(&app),
            again,
            "a forced rebuild (after a reload) always happens"
        );
    }

    /// A virtual signal whose sources are gone reports it once, not on every update.
    #[test]
    fn a_failing_virtual_signal_reports_once_until_a_reload() {
        let (_ctx, mut app) = two_signal_app();
        app.exec("wave virtual big {/t/cnt > 3}");
        app.virts[0].expr = "/t/nosuch + 1".into(); // as if its source vanished
        let errors = |app: &App| {
            app.log
                .iter()
                .filter(|l| l.starts_with("error") && l.contains("virtual signal big"))
                .count()
        };
        app.virts[0].fp += 1; // a source "grew"
        app.recompute_virtuals(false);
        assert_eq!(errors(&app), 1);
        app.virts[0].fp += 1;
        app.recompute_virtuals(false);
        app.recompute_virtuals(false);
        assert_eq!(errors(&app), 1, "not repeated on later updates");
        app.recompute_virtuals(true); // a reload tries again
        assert_eq!(errors(&app), 2);
    }

    /// The view stays inside the dump: nothing to scroll to before 0 ns or after the end,
    /// and no zooming out past the whole run.
    #[test]
    fn the_view_cannot_leave_the_recorded_time_range() {
        let (ctx, mut app) = cursors_app();
        let (start, end) = (app.wave.start as f64, app.wave.end as f64);
        let width = |a: &App| a.view_w as f64 * a.per_px;
        // scrolled past the start
        app.t0 = -500.0;
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.t0, start, "no view before 0 ns");
        // scrolled past the end
        app.t0 = end + 500.0;
        frame(&ctx, &mut app, vec![]);
        assert!(
            app.t0 + width(&app) <= end + 1e-6,
            "the right edge stays inside the dump"
        );
        // zoomed out beyond the whole run
        app.per_px *= 50.0;
        frame(&ctx, &mut app, vec![]);
        assert!(
            width(&app) <= end - start + 1e-6,
            "no zooming out past the whole run"
        );
        assert_eq!(app.t0, start);
        // through the keyboard: many zoom-outs
        for _ in 0..12 {
            frame(&ctx, &mut app, key_event(Key::Minus, Modifiers::NONE));
        }
        assert!(width(&app) <= end - start + 1e-6 && app.t0 >= start);
        // A drag that pulls the waveform to the right (the view to the left of the start).
        app.exec("wave zoom range 10ns 40ns");
        frame(&ctx, &mut app, vec![]);
        let y = 62.0;
        let at = |x: f32| Pos2::new(x, y);
        let btn = |x: f32, pressed| Event::PointerButton {
            pos: at(x),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let x0 = app.wave_left + 100.0;
        frame(&ctx, &mut app, vec![Event::PointerMoved(at(x0))]);
        frame(&ctx, &mut app, vec![btn(x0, true)]);
        for k in 1..=10 {
            frame(
                &ctx,
                &mut app,
                vec![Event::PointerMoved(at(x0 + 60.0 * k as f32))],
            );
        }
        frame(&ctx, &mut app, vec![btn(x0 + 600.0, false)]);
        assert!(
            app.t0 >= start,
            "dragging right past the start stops at it: {}",
            app.t0
        );
        // Commands cannot move it out either.
        app.exec("wave zoom range 90ns 400ns");
        frame(&ctx, &mut app, vec![]);
        assert!(
            app.t0 + width(&app) <= end + 1e-6,
            "{} + {}",
            app.t0,
            width(&app)
        );
    }

    /// A time the dump has not reached yet (the log runs ahead of the flushed dump) cannot
    /// be shown at once; it is shown after the dump grows, unless the user moves the view.
    #[test]
    fn a_time_past_the_dump_is_shown_once_the_dump_reaches_it() {
        let (ctx, mut app) = cursors_app();
        assert_eq!(app.wave.end, 100);
        app.cursor = Some(150);
        app.reveal(150);
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.pending_reveal, Some(150), "past the end: remembered");
        app.wave.end = 400; // the dump grew
        app.retry_reveal();
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.pending_reveal, None);
        let (lo, hi) = (app.t0, app.t0 + app.view_w as f64 * app.per_px);
        assert!(lo <= 150.0 && 150.0 <= hi, "150 is on screen: {lo} .. {hi}");
        // Still out of reach after growing: kept for later. Moving the view drops it.
        app.reveal(900);
        app.wave.end = 500;
        app.retry_reveal();
        assert_eq!(app.pending_reveal, Some(900));
        app.zoom_at(10.0, 2.0);
        assert_eq!(app.pending_reveal, None, "the user moved the view");
    }

    /// A command run at the top of a frame is clamped before ANY panel draws, so the cursor
    /// table (drawn before the waveform) agrees with it in the same frame.
    #[test]
    fn a_command_that_leaves_the_range_is_clamped_before_the_table_draws() {
        let (ctx, mut app) = cursors_app(); // dump 0..100 ns, Cursor 1 at 20, Cursor 2 at 80
        for _ in 0..30 {
            frame(&ctx, &mut app, vec![]);
        }
        app.queue.push_back("wave zoom range 90ns 400ns".into());
        let text = shape_text(&frame_out(&ctx, &mut app));
        // "80ns" appears in the name column, as a ruler tick, and (if Cursor 2 is on screen)
        // as its box in the table. With the view unclamped (90..400) the box is missing: 2.
        assert_eq!(text.matches("80ns").count(), 3, "{text}");
    }

    #[test]
    fn a_bit_slice_is_a_row_of_its_own() {
        let (ctx, mut app) = cursors_app();
        for l in [
            "wave clear",
            "add wave /t/cnt[2:1]",
            "add wave /t/cnt[2:1]",
            "add wave -color red /t/cnt[0]",
        ] {
            app.exec(l);
        }
        assert!(
            app.log.iter().all(|l| !l.starts_with("error")),
            "{:?}",
            app.log
        );
        assert_eq!(app.view.rows.len(), 2, "the same slice twice is one row");
        let sl = app
            .wave
            .signals
            .iter()
            .position(|s| s.path == "virtual.cnt[2:1]")
            .unwrap();
        assert_eq!(app.wave.signals[sl].width, 2);
        // cnt reaches 4 (100) at 35ns: bits 2:1 are 10
        let ch = app.wave.changes(sl).unwrap().clone();
        assert!(ch.iter().any(|c| c.0 == 35 && c.1 == b"10"), "{ch:?}");
        assert!(
            app.view.color.contains_key(
                &app.wave
                    .signals
                    .iter()
                    .position(|s| s.path == "virtual.cnt[0]")
                    .unwrap()
            )
        );
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let n = app.log.len();
        app.exec("add wave /t/cnt[9]");
        app.exec("add wave /t/cnt[1:2]");
        assert_eq!(app.log.len(), n + 2);
        assert!(
            app.log[n..].iter().all(|l| l.starts_with("error")),
            "{:?}",
            &app.log[n..]
        );
    }

    #[test]
    fn search_can_look_for_an_edge() {
        let mut app = with_dump();
        app.exec("search /t/clk rising");
        let c = app.cursor.expect("the cursor moved");
        let ch = app.wave.changes(app.selected.unwrap()).unwrap().clone();
        assert!(
            ch.iter().any(|x| x.0 == c && x.1 == b"1"),
            "a rising edge at {c}: {ch:?}"
        );
        app.exec("search /t/clk falling");
        let f = app.cursor.unwrap();
        assert!(f > c && ch.iter().any(|x| x.0 == f && x.1 == b"0"), "{f}");
        app.exec("search -prev /t/clk change");
        assert!(app.cursor.unwrap() < f);
    }

    #[test]
    fn the_value_under_the_pointer_is_shown() {
        let (ctx, mut app) = cursors_app();
        for l in ["wave clear", "add wave /t/cnt"] {
            app.exec(l);
        }
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let over = Pos2::new(app.wave_left + 200.0, 62.0);
        frame(&ctx, &mut app, vec![Event::PointerMoved(over)]);
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert!(text.contains("cnt = ") && text.contains("   @ "), "{text}");
        let names = Pos2::new(app.wave_left - 40.0, 62.0);
        frame(&ctx, &mut app, vec![Event::PointerMoved(names)]);
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert!(
            !text.contains("   @ "),
            "no readout over the name column: {text}"
        );
    }

    #[test]
    fn stats_and_csv_cover_the_span_between_the_cursors() {
        let (_ctx, mut app) = two_signal_app();
        app.snap = false;
        app.cursor = Some(20);
        app.exec("wave cursor add 80ns");
        app.exec("wave stats");
        let log = app.log.join("\n");
        assert!(log.contains("stats 20ns .. 80ns"), "{log}");
        assert!(log.contains("t.clk: ") && log.contains(" rising"), "{log}");
        assert!(log.contains("t.cnt: ") && log.contains(" -> "), "{log}");
        app.exec("wave stats nomatch*");
        assert!(app.log.last().unwrap().starts_with("error: no signal"));
        let file = std::path::Path::new(&crate::testutil::dump()).with_file_name("export.csv");
        app.exec(&format!("wave export {{{}}}", file.display()));
        let csv = std::fs::read_to_string(&file).unwrap();
        let mut lines = csv.lines();
        assert_eq!(lines.next(), Some("time (ns),t.clk,t.cnt"));
        let rows: Vec<&str> = lines.collect();
        assert!(rows.len() >= 2 && rows[0].starts_with("20,"), "{rows:?}");
        assert!(rows.iter().all(|r| r.split(',').count() == 3), "{rows:?}");
        let last: u64 = rows
            .last()
            .unwrap()
            .split(',')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!((20..=80).contains(&last), "{rows:?}");
    }

    #[test]
    fn a_huge_export_is_refused_and_a_pasted_non_signal_adds_nothing() {
        assert!(export_size_ok(EXPORT_MAX).is_ok());
        assert!(
            export_size_ok(EXPORT_MAX + 1)
                .unwrap_err()
                .contains("narrower")
        );
        let (ctx, mut app) = two_signal_app();
        // the command itself refuses, and writes nothing
        for i in 0..=EXPORT_MAX {
            app.wave
                .add_virtual(&format!("v{i}"), 1, vec![(0, b"0".to_vec())]);
        }
        let file = std::path::Path::new(&crate::testutil::dump()).with_file_name("big.csv");
        let _ = std::fs::remove_file(&file);
        app.exec(&format!("wave export {{{}}} /virtual/*", file.display()));
        assert!(
            app.log.last().unwrap().contains("too many"),
            "{:?}",
            app.log.last()
        );
        assert!(!file.exists());
        app.log.clear();
        app.exec("wave clear");
        frame(
            &ctx,
            &mut app,
            vec![Event::Paste("/home/me/foo.sv\n/t/cnt".into())],
        );
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.view.rows.len(), 1);
        assert!(
            app.log.iter().all(|l| !l.starts_with("error")),
            "{:?}",
            app.log
        );
    }

    #[test]
    fn ctrl_c_copies_the_selected_paths_and_ctrl_v_adds_pasted_paths() {
        let (ctx, mut app) = two_signal_app();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        app.select_row(1);
        let raw = |e: Event| RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
            events: vec![e],
            ..Default::default()
        };
        let out = ctx.run_ui(raw(Event::Copy), |ui| app.show(ui));
        let copied: String = out
            .platform_output
            .commands
            .iter()
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        assert!(
            copied.contains("/t/cnt") && !copied.contains("/t/clk"),
            "{copied}"
        );
        app.exec("wave clear");
        frame(
            &ctx,
            &mut app,
            vec![Event::Paste("/t/cnt\nnot a path\n/t/clk".into())],
        );
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.view.rows.len(), 2, "{:?}", app.log);
    }

    #[test]
    fn copied_text_has_the_path_and_the_value_at_the_cursor() {
        let (_ctx, mut app) = cursors_app();
        app.exec("wave clear");
        app.exec("add wave /t/cnt");
        app.exec("wave cursor 35ns");
        let i = app
            .wave
            .signals
            .iter()
            .position(|s| s.path == "t.cnt")
            .unwrap();
        assert_eq!(app.copy_names(&[i]), "/t/cnt");
        let want = format!("cnt = {}", app.value_text_at(i, 35).unwrap());
        assert_eq!(app.copy_values(&[i]), want);
        assert_ne!(app.value_text_at(i, 35), app.value_text_at(i, 5));
    }

    #[test]
    fn ctrl_f_focuses_the_console_with_a_search() {
        let (ctx, mut app) = cursors_app();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        frame(&ctx, &mut app, key_event(Key::F, Modifiers::COMMAND));
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert_eq!(app.input, "search ");
        assert!(ctx.text_edit_focused());
    }

    #[test]
    fn a_screenshot_is_written_as_a_png() {
        let (ctx, mut app) = cursors_app();
        let f = std::path::Path::new(&crate::testutil::dump()).with_file_name("shot.png");
        let _ = std::fs::remove_file(&f);
        app.exec(&format!("wave screenshot {}", f.display()));
        assert!(app.shot_file.is_some());
        let image = std::sync::Arc::new(egui::ColorImage::filled([4, 3], Color32::RED));
        frame(
            &ctx,
            &mut app,
            vec![Event::Screenshot {
                viewport_id: egui::ViewportId::ROOT,
                user_data: Default::default(),
                image,
            }],
        );
        let b = std::fs::read(&f).expect("the png was written");
        assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n");
        assert!(app.shot_file.is_none());
        assert!(
            app.log.iter().any(|l| l.starts_with("saved ")),
            "{:?}",
            app.log
        );
    }

    #[test]
    fn the_editor_command_gets_the_file_and_line() {
        assert_eq!(editor_command("", "a.sv", "7"), ["xdg-open", "a.sv"]);
        assert_eq!(editor_command("vim", "a.sv", "7"), ["vim", "+7", "a.sv"]);
        assert_eq!(
            editor_command("code -g {file}:{line}", "a.sv", "7"),
            ["code", "-g", "a.sv:7"]
        );
    }

    /// Frames until a background restart has been swapped in.
    fn wait_restart(ctx: &egui::Context, app: &mut App) {
        let t = std::time::Instant::now();
        while app.restarting.is_some() || !app.queue.is_empty() {
            assert!(t.elapsed().as_secs() < 60, "the restart never finished");
            frame(ctx, app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// With run control the new simulation's console must work: the old socket is gone, a
    /// new one is connected, and `run` advances the new run.
    #[test]
    fn an_interactive_restart_gives_a_working_console() {
        let l = Launch {
            args: vec![crate::testutil::long_design()],
            interactive: true,
        };
        let s = spawn_sim(&l).unwrap();
        let first = s.path.clone();
        std::fs::write(std::path::Path::new(&first).with_extension("sock"), b"").ok(); // a stale file to be removed
        let mut app = App::new(s.path, Some(s.child)).unwrap();
        (app.launch, app.ctl) = (Some(l), s.ctl);
        let ctx = egui::Context::default();
        app.exec("restart");
        wait_restart(&ctx, &mut app);
        assert!(
            app.log.iter().all(|l| !l.starts_with("error")),
            "{:?}",
            app.log
        );
        assert!(!std::path::Path::new(&first).with_extension("sock").exists());
        assert!(app.ctl.is_some(), "a new control connection");
        let t = std::time::Instant::now();
        while !app.ctl.as_ref().unwrap().state.is_paused() {
            assert!(t.elapsed().as_secs() < 30, "never paused");
            frame(&ctx, &mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        app.exec("run 100");
        while app.ctl.as_ref().unwrap().state.time() < 100 {
            assert!(t.elapsed().as_secs() < 30, "run never finished");
            frame(&ctx, &mut app, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn a_failed_restart_keeps_the_old_run() {
        let mut app = with_dump();
        app.launch = Some(Launch {
            args: vec!["/no/such/design.sv".into()],
            interactive: false,
        });
        let before = app.path.clone();
        app.exec("restart");
        let ctx = egui::Context::default();
        wait_restart(&ctx, &mut app);
        assert!(
            app.log.iter().any(|l| l.starts_with("error: restart")),
            "{:?}",
            app.log
        );
        assert_eq!(app.path, before);
    }

    #[test]
    fn a_local_wave_do_replaces_the_default_rows() {
        let mut app = with_dump();
        assert!(
            app.view.rows.len() >= 2,
            "the window starts with default rows"
        );
        let f = std::path::Path::new(&crate::testutil::dump()).with_file_name("wave.do");
        std::fs::write(&f, "add wave /t/cnt\n").unwrap();
        app.load_local_do(&f);
        let ctx = egui::Context::default();
        for _ in 0..6 {
            frame(&ctx, &mut app, vec![]);
        }
        assert_eq!(app.view.rows.len(), 1, "{:?}", app.view.rows);
        // a script given on the command line wins
        let mut b = with_dump();
        b.startup_do = Some("x.do".into());
        b.load_local_do(&f);
        assert_eq!(b.startup_do.as_deref(), Some("x.do"));
    }

    #[test]
    fn slices_of_same_named_signals_get_different_names() {
        let mut app = App::new(crate::testutil::units_dump(), None).unwrap();
        for l in [
            "wave clear",
            "add wave /tb/u1/q[1]",
            "add wave /tb/u2/q[1]",
            "wave expand /tb/u1/q",
        ] {
            app.exec(l);
        }
        assert!(
            app.log.iter().all(|l| !l.starts_with("error")),
            "{:?}",
            app.log
        );
        for p in [
            "virtual.tb.u1.q[1]",
            "virtual.tb.u2.q[1]",
            "virtual.tb.u1.q[0]",
        ] {
            assert!(app.wave.signals.iter().any(|s| s.path == p), "{p}");
        }
        assert_eq!(
            app.view.rows.len(),
            3,
            "u1.q[1] is the same row from expand"
        );
    }

    #[test]
    fn an_edge_search_clears_the_older_value_search() {
        let mut app = with_dump();
        app.exec("search /t/cnt 5");
        assert!(app.last_search.is_some());
        app.exec("search /t/clk rising");
        assert!(app.last_search.is_none());
    }

    /// Ctrl+R and the `restart` command start the simulation again and keep the rows.
    #[test]
    fn restart_runs_the_simulation_again_and_keeps_the_window() {
        let l = Launch {
            args: vec![crate::testutil::long_design()],
            interactive: false,
        };
        let s = spawn_sim(&l).unwrap();
        let first = s.path.clone();
        let mut app = App::new(s.path, Some(s.child)).unwrap();
        app.launch = Some(l);
        app.exec("wave clear");
        app.exec("add wave -color red /t/cnt");
        app.exec("restart");
        let ctx = egui::Context::default();
        assert!(app.restarting.is_some(), "it starts in the background");
        wait_restart(&ctx, &mut app);
        assert!(
            app.log.iter().all(|l| !l.starts_with("error")),
            "{:?}",
            app.log
        );
        assert!(app.log.iter().any(|l| l == "restarted"));
        assert_ne!(app.path, first);
        assert!(
            !std::path::Path::new(&first).exists(),
            "the old dump is removed"
        );
        assert!(app.running(), "a new simulation is running");
        assert_eq!(app.view.rows.len(), 1);
        let i = app.selected.or(app.view.sigs().first().copied()).unwrap();
        assert!(app.view.color.contains_key(&i), "the colour survived");
        // Ctrl+R in the window queues it
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        frame(&ctx, &mut app, key_event(Key::R, Modifiers::COMMAND));
        frame(&ctx, &mut app, vec![]);
        wait_restart(&ctx, &mut app);
        assert_eq!(
            app.log.iter().filter(|l| *l == "restarted").count(),
            2,
            "Ctrl+R restarted it"
        );
    }

    #[test]
    fn a_dump_that_is_not_ours_cannot_be_restarted() {
        let mut app = with_dump();
        app.exec("restart");
        assert!(
            app.log.last().unwrap().starts_with("error: restart"),
            "{:?}",
            app.log
        );
    }

    /// A script that runs the simulation again overwrites the file: the window starts over on it.
    #[test]
    fn a_dump_written_over_by_a_new_run_is_reloaded() {
        let (a, b) = (crate::testutil::dump(), crate::testutil::units_dump());
        let (big, small) =
            if std::fs::metadata(&a).unwrap().len() >= std::fs::metadata(&b).unwrap().len() {
                (a, b)
            } else {
                (b, a)
            };
        let copy = std::path::Path::new(&big).with_file_name("overwritten.fst");
        std::fs::copy(&big, &copy).unwrap();
        let mut app = App::new(copy.to_string_lossy().into_owned(), None).unwrap();
        let old_end = app.wave.end;
        std::fs::copy(&small, &copy).unwrap();
        assert!(app.wave.file_shrunk());
        app.poll();
        assert!(!app.wave.file_shrunk());
        assert_eq!(app.wave.end, Wave::open(&small).unwrap().end);
        let _ = old_end;
    }

    #[test]
    fn add_wave_r_takes_a_scope_and_everything_below() {
        let mut app = App::new(crate::testutil::units_dump(), None).unwrap();
        app.exec("wave clear");
        app.exec("add wave /tb/u1");
        assert!(
            app.view.rows.is_empty(),
            "without -r a scope adds nothing: {:?}",
            app.log
        );
        app.exec("add wave -r /tb/u1");
        let paths: Vec<_> = app
            .view
            .sigs()
            .iter()
            .map(|&i| app.wave.signals[i].path.clone())
            .collect();
        assert_eq!(paths, ["tb.u1.clk", "tb.u1.q"], "{paths:?}");
        app.exec("wave clear");
        app.exec("add wave -r /tb");
        assert!(
            app.view.rows.len() == 5,
            "both instances below tb: {}",
            app.view.rows.len()
        );
        app.exec("wave clear");
        app.exec("add wave -r /tb/u1/q");
        assert_eq!(app.view.rows.len(), 1, "a signal name still works with -r");
    }

    #[test]
    fn search_x_finds_unknown_values() {
        let mut app = App::new(crate::testutil::unknown_dump(), None).unwrap();
        app.exec("search /t/a x");
        assert_eq!(app.cursor, Some(5), "{:?}", app.log);
        app.exec("search /t/a x");
        assert_eq!(app.cursor, Some(15), "z counts too: {:?}", app.log);
        app.exec("search /t/a x");
        assert!(
            app.log
                .last()
                .unwrap()
                .starts_with("error: search: no unknown"),
            "{:?}",
            app.log
        );
        app.exec("search -prev /t/a x");
        assert_eq!(app.cursor, Some(5));
    }

    #[test]
    fn open_shows_another_dump_and_keeps_the_old_on_a_bad_file() {
        let mut app = with_dump();
        let before = app.path.clone();
        app.exec("open /no/such/file.fst");
        assert!(
            app.log.last().unwrap().starts_with("error"),
            "{:?}",
            app.log
        );
        assert_eq!(app.path, before);
        let other = crate::testutil::units_dump();
        app.exec(&format!("open {{{other}}}"));
        assert_eq!(app.path, other);
        assert!(app.wave.signals.iter().any(|s| s.path == "tb.u1.q"));
        assert_eq!(app.recent.first(), Some(&other));
    }

    #[test]
    fn recent_files_are_newest_first_without_repeats() {
        let mut l: Vec<String> = vec![];
        for p in ["a", "b", "a", "c"] {
            push_recent(&mut l, p);
        }
        assert_eq!(l, ["c", "a", "b"]);
        for k in 0..20 {
            push_recent(&mut l, &k.to_string());
        }
        assert_eq!(l.len(), RECENT_MAX);
    }

    #[test]
    fn a_dropped_fst_file_opens() {
        let (ctx, mut app) = cursors_app();
        let other = crate::testutil::units_dump();
        let raw = RawInput {
            dropped_files: vec![egui::DroppedFile {
                path: Some(other.clone().into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let _ = ctx.run_ui(raw, |ui| app.show(ui));
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert_eq!(app.path, other, "{:?}", app.log);
    }

    #[test]
    fn up_and_down_select_rows_and_alt_moves_them() {
        let (ctx, mut app) = two_signal_app(); // clk, cnt
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        frame(&ctx, &mut app, key_event(Key::ArrowDown, Modifiers::NONE));
        assert_eq!(app.sel_row, Some(0), "from nothing, Down takes the first");
        frame(&ctx, &mut app, key_event(Key::ArrowDown, Modifiers::NONE));
        assert_eq!(app.sel_row, Some(1));
        frame(&ctx, &mut app, key_event(Key::ArrowDown, Modifiers::NONE));
        assert_eq!(app.sel_row, Some(1), "stays on the last");
        let (clk, cnt) = (app.view.rows[0].clone(), app.view.rows[1].clone());
        frame(&ctx, &mut app, key_event(Key::ArrowUp, Modifiers::ALT));
        assert_eq!(app.view.rows, [cnt, clk], "Alt+Up moved it");
        assert_eq!(app.sel_row, Some(0), "and the selection went with it");
        frame(&ctx, &mut app, key_event(Key::ArrowUp, Modifiers::ALT));
        assert_eq!(app.sel_row, Some(0), "nowhere to go");
    }

    fn mouse(
        ctx: &egui::Context,
        app: &mut App,
        pos: Pos2,
        button: egui::PointerButton,
        drag_to: Option<Pos2>,
    ) {
        let b = |p: Pos2, pressed| Event::PointerButton {
            pos: p,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(ctx, app, vec![Event::PointerMoved(pos)]);
        frame(ctx, app, vec![b(pos, true)]);
        if let Some(to) = drag_to {
            for k in 1..=5 {
                let p = pos + (to - pos) * (k as f32 / 5.0);
                frame(ctx, app, vec![Event::PointerMoved(p)]);
            }
            frame(ctx, app, vec![b(to, false)]);
        } else {
            frame(ctx, app, vec![b(pos, false)]);
        }
        for _ in 0..2 {
            frame(ctx, app, vec![]);
        }
    }

    #[test]
    fn the_name_buttons_step_to_the_previous_and_next_change() {
        let (ctx, mut app) = cursors_app();
        app.exec("wave clear");
        app.exec("add wave /t/cnt");
        for _ in 0..4 {
            frame(&ctx, &mut app, vec![]);
        }
        app.exec("wave cursor 40ns");
        let left = app.wave_left;
        let y = 62.0;
        frame(
            &ctx,
            &mut app,
            vec![Event::PointerMoved(Pos2::new(left - 100.0, y))],
        );
        let drawn = shape_text(&frame_out(&ctx, &mut app));
        let _ = drawn; // the buttons are shapes, not text: the clicks below are the check
        mouse(
            &ctx,
            &mut app,
            Pos2::new(left - 15.0, y),
            egui::PointerButton::Primary,
            None,
        );
        let next = app.cursor.unwrap();
        assert!(next > 40, "the next button went forward: {next}");
        mouse(
            &ctx,
            &mut app,
            Pos2::new(left - 33.0, y),
            egui::PointerButton::Primary,
            None,
        );
        mouse(
            &ctx,
            &mut app,
            Pos2::new(left - 33.0, y),
            egui::PointerButton::Primary,
            None,
        );
        assert!(
            app.cursor.unwrap() < 40,
            "the previous button went back: {:?}",
            app.cursor
        );
        assert_eq!(app.sel_row, Some(0));
    }

    #[test]
    fn dragging_with_the_middle_button_pans() {
        let (ctx, mut app) = cursors_app();
        app.exec("wave zoom range 20ns 40ns");
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let before = app.t0;
        let from = Pos2::new(app.wave_left + 300.0, 100.0);
        mouse(
            &ctx,
            &mut app,
            from,
            egui::PointerButton::Middle,
            Some(from - Vec2::new(150.0, 0.0)),
        );
        assert!(
            app.t0 > before,
            "dragged left: the view moves right in time ({before} -> {})",
            app.t0
        );
    }

    #[test]
    fn the_transcript_filter_keeps_matching_lines() {
        let (ctx, mut app) = cursors_app();
        app.log = vec!["alpha one".into(), "beta two".into(), "alpha three".into()];
        assert_eq!(app.log_lines(), None);
        app.log_filter = "alpha".into();
        assert_eq!(app.log_lines(), Some(vec![0, 2]));
        for _ in 0..4 {
            frame(&ctx, &mut app, vec![]);
        }
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert!(
            text.contains("alpha one") && !text.contains("beta two"),
            "{text}"
        );
    }

    #[test]
    fn a_finished_dumps_layout_remembers_its_cursors() {
        let p = crate::testutil::dump();
        let file =
            std::env::temp_dir().join(format!("xezim_wave_cursors_{}.do", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut a = App::new(p.clone(), None).unwrap();
        for l in [
            "wave clear",
            "add wave /t/cnt",
            "wave cursor 35ns",
            "wave marker 60ns",
            "wave cursor add 10ns",
        ] {
            a.exec(l);
        }
        a.layout = Some(file.clone());
        a.save_layout();
        let mut b = App::new(p, None).unwrap();
        b.layout = Some(file.clone());
        b.queue_layout();
        b.pump();
        assert_eq!((b.cursor, b.marker), (Some(35), Some(60)), "{:?}", b.log);
        assert_eq!(b.extra.len(), 1);
        // a live simulation's layout keeps no cursors: they belong to that run
        let mut c = App::new(crate::testutil::dump(), None).unwrap();
        c.child = Some(
            std::process::Command::new("sleep")
                .arg("30")
                .spawn()
                .unwrap(),
        );
        c.layout = Some(file.clone());
        c.view = a.view.clone();
        c.cursor = Some(5);
        c.save_layout();
        let text = std::fs::read_to_string(&file).unwrap();
        c.child.take().map(|mut k| (k.kill(), k.wait()));
        assert!(!text.contains("wave cursor"), "{text}");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn x_cycles_the_radix_of_the_selected_rows() {
        let (ctx, mut app) = two_signal_app(); // clk, cnt
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let cnt = app.view.sigs()[1];
        app.select_row(1);
        let seen: Vec<Radix> = (0..5)
            .map(|_| {
                frame(&ctx, &mut app, key_event(Key::X, Modifiers::NONE));
                app.radix_of(cnt)
            })
            .collect();
        assert_eq!(
            seen,
            [
                Radix::Bin,
                Radix::Dec,
                Radix::Signed,
                Radix::Hex,
                Radix::Bin
            ]
        );
        // with two rows selected both change
        app.select_row(0);
        app.toggle_row(1);
        frame(&ctx, &mut app, key_event(Key::X, Modifiers::NONE));
        let clk = app.view.sigs()[0];
        assert_eq!(app.radix_of(clk), app.radix_of(cnt));
    }

    #[test]
    fn the_hover_box_lists_a_bus_in_every_radix() {
        let (ctx, mut app) = cursors_app();
        for l in ["wave clear", "add wave /t/cnt", "add wave /t/clk"] {
            app.exec(l);
        }
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let over = Pos2::new(app.wave_left + 200.0, 62.0);
        frame(&ctx, &mut app, vec![Event::PointerMoved(over)]);
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert!(
            text.contains("hex ") && text.contains("bin ") && text.contains("dec "),
            "{text}"
        );
    }

    #[test]
    fn f2_renames_the_selected_row_in_place() {
        let (ctx, mut app) = two_signal_app();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        app.select_row(1);
        frame(&ctx, &mut app, key_event(Key::F2, Modifiers::NONE));
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.rename.is_some(), "the box is open");
        frame(&ctx, &mut app, vec![Event::Text("counter".into())]);
        frame(&ctx, &mut app, key_event(Key::Enter, Modifiers::NONE));
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        let cnt = app.view.sigs()[1];
        assert_eq!(
            app.view.alias.get(&cnt).map(String::as_str),
            Some("counter")
        );
        assert!(app.rename.is_none());
        // Esc cancels
        app.select_row(1);
        frame(&ctx, &mut app, key_event(Key::F2, Modifiers::NONE));
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        frame(&ctx, &mut app, vec![Event::Text("x".into())]);
        frame(&ctx, &mut app, key_event(Key::Escape, Modifiers::NONE));
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert_eq!(
            app.view.alias.get(&cnt).map(String::as_str),
            Some("counter")
        );
    }

    #[test]
    fn number_keys_save_and_recall_a_view() {
        let (ctx, mut app) = cursors_app();
        app.exec("wave zoom range 20ns 40ns");
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let saved = (app.t0, app.per_px);
        frame(&ctx, &mut app, key_event(Key::Num2, Modifiers::NONE));
        assert!(
            app.bookmarks.is_empty(),
            "nothing saved under 2 yet, and no error"
        );
        frame(&ctx, &mut app, key_event(Key::Num2, Modifiers::COMMAND));
        frame(&ctx, &mut app, vec![]);
        assert!(app.bookmarks.iter().any(|b| b.name == "2"), "{:?}", app.log);
        app.exec("wave zoom full");
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert_ne!((app.t0, app.per_px), saved);
        frame(&ctx, &mut app, key_event(Key::Num2, Modifiers::NONE));
        frame(&ctx, &mut app, vec![]);
        assert_eq!((app.t0, app.per_px), saved);
    }

    #[test]
    fn c_zooms_to_the_span_between_the_cursors() {
        let (ctx, mut app) = cursors_app();
        (app.extra.clear(), app.marker = None);
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        app.exec("wave cursor 30ns");
        frame(&ctx, &mut app, key_event(Key::C, Modifiers::NONE));
        assert!(
            app.log.last().unwrap().contains("two cursors"),
            "{:?}",
            app.log
        );
        app.exec("wave marker 50ns");
        let w = app.view_w as f64;
        frame(&ctx, &mut app, key_event(Key::C, Modifiers::NONE));
        let (lo, hi) = (app.t0, app.t0 + w * app.per_px);
        assert!(lo <= 30.0 && hi >= 50.0 && hi - lo < 30.0, "{lo} .. {hi}");
        app.exec("wave zoom full");
        app.exec("wave zoom cursors");
        assert!(app.per_px * w < 30.0, "the command does the same");
    }

    #[test]
    fn the_sizes_file_round_trips_and_ignores_rubbish() {
        let s = Sizes {
            win: Some([1500.0, 900.0]),
            maximized: true,
            console: 222.0,
            messages: 99.0,
            scopes: 333.0,
            names: 250.0,
        };
        assert_eq!(Sizes::parse(&s.to_text()), s);
        let bad =
            Sizes::parse("console nan\nscopes -5\nwin 1 2\nnonsense\nmessages abc\nnames 1e9");
        assert_eq!(bad.console, Sizes::default().console);
        assert_eq!(bad.scopes, 100.0);
        assert_eq!(bad.win, Some([400.0, 300.0]));
        assert_eq!(bad.names, 1500.0);
        // the window records what the panels are
        let (ctx, mut app) = cursors_app();
        for _ in 0..30 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(
            app.sizes.console > 60.0 && app.sizes.scopes > 100.0,
            "{:?}",
            app.sizes
        );
        assert_eq!(app.sizes.names, app.name_w);
    }

    #[test]
    fn a_test_window_writes_no_config_files() {
        let mut app = with_dump();
        app.exec(&format!("open {{{}}}", crate::testutil::units_dump()));
        // persist is off: save_recent did nothing (the user's real file is not touched)
        assert!(!app.persist);
    }

    #[test]
    fn the_title_shows_the_design_and_that_it_runs() {
        assert_eq!(
            window_title("d.sv", true, "40ns"),
            "● d.sv [40ns] - xezim-wave"
        );
        assert_eq!(
            window_title("d.fst", false, "1us"),
            "d.fst [1us] - xezim-wave"
        );
    }

    #[test]
    fn the_relative_axis_counts_from_cursor_1() {
        let (ctx, mut app) = cursors_app();
        app.exec("wave cursor 40ns");
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let absolute = shape_text(&frame_out(&ctx, &mut app));
        assert!(!absolute.contains("+20ns"), "{absolute}");
        app.exec("wave axis relative");
        assert_eq!(app.axis_label(60.0), "+20ns");
        assert_eq!(app.axis_label(10.0), "-30ns");
        let rel = shape_text(&frame_out(&ctx, &mut app));
        assert!(rel.contains("+20ns") && rel.contains("-20ns"), "{rel}");
        assert!(app.export_do(false).contains("wave axis relative"));
        app.exec("wave axis absolute");
        assert_eq!(app.axis_label(60.0), "60ns");
        assert!(parse_err("wave axis sideways"));
    }

    fn parse_err(l: &str) -> bool {
        cmd::parse(l).is_err()
    }

    #[test]
    fn the_messages_pane_filters_by_text_and_scope() {
        let mut app = with_dump();
        let mk = |t, scope: &str, text: &str| msgs::Message {
            t,
            sev: msgs::Sev::Error,
            scope: scope.into(),
            text: text.into(),
            loc: String::new(),
        };
        app.msgs = vec![
            mk(1, "env.sb", "sum mismatch"),
            mk(2, "env.drv", "late"),
            mk(3, "env.sb", "fine"),
        ];
        assert_eq!(app.visible_msgs(), [0, 1, 2]);
        app.msg_filter = "mismatch".into();
        assert_eq!(app.visible_msgs(), [0]);
        app.msg_filter = "drv".into();
        assert_eq!(app.visible_msgs(), [1], "the scope counts too");
        assert!(app.msg_text(1).contains("late") && app.msg_text(1).contains("ERROR"));
    }

    #[test]
    fn add_wave_r_makes_a_group_per_scope() {
        let mut app = App::new(crate::testutil::units_dump(), None).unwrap();
        app.exec("wave clear");
        app.exec("add wave -r /tb");
        let groups: std::collections::BTreeSet<&String> = app.view.group.values().collect();
        let want = ["/tb", "/tb/u1", "/tb/u2"].map(String::from);
        assert_eq!(groups, want.iter().collect(), "{groups:?}");
        app.exec("wave clear");
        app.view.group.clear(); // (wave clear keeps the old groups)
        app.exec("add wave -r /tb/u1/q");
        assert!(app.view.group.is_empty(), "a single signal gets no group");
        app.exec("wave clear");
        app.exec("add wave -r -group mine /tb/u1");
        assert!(app.view.group.values().all(|g| g == "mine"));
    }

    #[test]
    fn the_hover_box_leaves_out_radixes_that_do_not_fit() {
        let mut app = App::new(crate::testutil::wide_dump(), None).unwrap();
        for l in ["wave clear", "add wave /t/w", "add wave /t/n"] {
            app.exec(l);
        }
        let ctx = egui::Context::default();
        for _ in 0..4 {
            frame(&ctx, &mut app, vec![]);
        }
        let over = |app: &App, row: f32| Pos2::new(app.wave_left + 200.0, 62.0 + row);
        let p = over(&app, 0.0);
        frame(&ctx, &mut app, vec![Event::PointerMoved(p)]);
        let wide = shape_text(&frame_out(&ctx, &mut app));
        assert!(
            wide.contains("hex ") && !wide.contains("bin ") && !wide.contains("dec "),
            "{wide}"
        );
        let p = over(&app, 24.0);
        frame(&ctx, &mut app, vec![Event::PointerMoved(p)]);
        let narrow = shape_text(&frame_out(&ctx, &mut app));
        assert!(
            narrow.contains("bin ") && narrow.contains("dec "),
            "{narrow}"
        );
    }

    #[test]
    fn opening_another_design_drops_the_old_virtual_signals() {
        let mut app = with_dump();
        app.exec("wave virtual big {/t/cnt > 3}");
        assert_eq!(app.virts.len(), 1);
        app.exec(&format!("open {{{}}}", crate::testutil::units_dump()));
        assert!(app.virts.is_empty());
        assert!(!app.export_do(false).contains("defvirtual"));
        assert!(
            app.log.iter().all(|l| !l.starts_with("error")),
            "{:?}",
            app.log
        );
    }

    #[test]
    fn a_window_that_is_not_persisting_never_picks_a_layout_path() {
        let mut app = with_dump();
        app.restore_layout();
        assert!(app.layout.is_none());
        app.exec(&format!("open {{{}}}", crate::testutil::units_dump()));
        assert!(app.layout.is_none());
    }

    #[test]
    fn a_remembered_size_is_the_size_you_get_back() {
        let mut app = with_dump(); // fresh: a panel that already has a size ignores the default
        let ctx = egui::Context::default();
        app.sizes.console = 200.0;
        app.sizes.scopes = 300.0;
        for _ in 0..40 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(
            (app.sizes.console - 200.0).abs() < 1.0,
            "console {}",
            app.sizes.console
        );
        assert!(
            (app.sizes.scopes - 300.0).abs() < 1.0,
            "scopes {}",
            app.sizes.scopes
        );
    }

    #[test]
    fn a_rename_box_closes_when_its_row_moves() {
        let (ctx, mut app) = two_signal_app();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        app.select_row(1);
        frame(&ctx, &mut app, key_event(Key::F2, Modifiers::NONE));
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.rename.is_some());
        app.view.rows.remove(0); // row 1 is now a different row (or gone)
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(
            app.rename.is_none(),
            "it must not rename whatever is there now"
        );
    }

    #[test]
    fn the_transcript_filter_list_follows_new_and_removed_lines() {
        let mut app = with_dump();
        app.log = vec!["a1".into(), "b".into(), "a2".into()];
        app.log_filter = "a".into();
        assert_eq!(app.log_lines(), Some(vec![0, 2]));
        app.log.push("a3".into());
        app.log.push("zzz".into());
        assert_eq!(
            app.log_lines(),
            Some(vec![0, 2, 3]),
            "only the new lines were scanned"
        );
        app.log.drain(..1);
        app.log_gen += 1;
        assert_eq!(
            app.log_lines(),
            Some(vec![1, 2]),
            "lines removed at the front: rebuilt"
        );
        app.log_filter = "zz".into();
        assert_eq!(app.log_lines(), Some(vec![3]));
        app.log.clear();
        assert_eq!(
            app.log_lines(),
            Some(vec![]),
            "a shorter log than the cache saw: rebuilt"
        );
    }

    #[test]
    fn no_layout_keeps_saved_layouts_out_of_a_later_open() {
        let mut app = with_dump();
        (app.persist, app.no_layout) = (true, true);
        app.restore_layout();
        assert!(app.layout.is_none());
    }

    /// Wait for the background read of a results file to finish.
    fn wait_cov(app: &mut App) {
        let t = std::time::Instant::now();
        while app.cov_job.is_some() {
            assert!(
                t.elapsed().as_secs() < 10,
                "the results file was never read"
            );
            app.finish_cov();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn msg(t: u64, scope: &str, text: &str) -> msgs::Message {
        msgs::Message {
            t,
            sev: msgs::Sev::Error,
            scope: scope.into(),
            text: text.into(),
            loc: String::new(),
        }
    }

    #[test]
    fn the_coverage_window_lists_failures_and_covers_never_hit() {
        let (json, _) = crate::testutil::assert_run();
        let mut app = with_dump();
        app.exec(&format!("coverage open {{{json}}}"));
        wait_cov(&mut app);
        assert!(
            app.log.iter().all(|l| !l.starts_with("error")),
            "{:?}",
            app.log
        );
        assert!(app.show_cov && app.cov.is_some());
        let ctx = egui::Context::default();
        for _ in 0..4 {
            frame(&ctx, &mut app, vec![]);
        }
        let text = shape_text(&frame_out(&ctx, &mut app));
        for want in [
            "FAIL",
            "never hit",
            "p_five",
            "c_never",
            "2 failing",
            "covers never hit",
        ] {
            assert!(text.contains(want), "{want}: {text}");
        }
        // the filter narrows the table
        app.cov_ui.filter = "c_*".into();
        frame(&ctx, &mut app, vec![]);
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert!(
            text.contains("c_never") && !text.contains("p_five"),
            "{text}"
        );
        app.cov_ui.tab = covui::Tab::Groups;
        app.cov_ui.filter.clear();
        frame(&ctx, &mut app, vec![]);
        assert!(shape_text(&frame_out(&ctx, &mut app)).contains("cg  -  "));
        app.cov_ui.tab = covui::Tab::Code;
        frame(&ctx, &mut app, vec![]);
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert!(
            text.contains("statement ") && text.contains("[t]"),
            "{text}"
        );
        app.exec("coverage hide");
        assert!(!app.show_cov);
        app.exec("coverage nonsense");
        assert!(app.log.last().unwrap().starts_with("error: coverage"));
    }

    #[test]
    fn a_results_file_written_by_this_run_is_picked_up_and_an_old_one_is_not() {
        let (json, _) = crate::testutil::assert_run();
        let file = std::path::Path::new(&json).with_file_name("picked-up.json");
        std::fs::copy(&json, &file).unwrap();
        let hour = std::time::Duration::from_secs(3600);
        let mut now = with_dump();
        now.cov_path = Some(file.clone());
        now.started = std::time::SystemTime::now() - hour; // the file is newer than the window
        now.poll();
        wait_cov(&mut now);
        assert!(now.cov.is_some(), "{:?}", now.log);
        assert!(now.cov_fail_names.contains("p_five"));
        let n = now.log.len();
        now.poll();
        wait_cov(&mut now);
        assert_eq!(now.log.len(), n, "the same file version is read once");
        let mut old = with_dump();
        old.cov_path = Some(file);
        old.started = std::time::SystemTime::now() + hour; // the file is from an earlier run
        old.poll();
        assert!(old.cov.is_none());
        old.exec("coverage reload");
        wait_cov(&mut old);
        assert!(old.cov.is_some(), "asking for it reads it anyway");
        // a missing file is an error when asked for, silence when polled
        let mut none = with_dump();
        none.cov_path = Some("/no/such/cov.json".into());
        none.poll();
        assert!(none.log.is_empty());
        none.exec("coverage reload");
        assert!(none.log.last().unwrap().starts_with("error: coverage"));
    }

    #[test]
    fn assertion_failures_are_marked_and_can_be_jumped_to() {
        let (json, _) = crate::testutil::assert_run();
        let mut app = with_dump();
        app.exec(&format!("coverage open {{{json}}}"));
        wait_cov(&mut app);
        app.msgs = vec![
            msg(10, "t", "Assertion error."),
            msg(20, "env.drv", "plain error"),
            msg(30, "t.p_five", "a hit five"), // the assertion's own text: found by its label
            msg(40, "t", "Assertion error."),
        ];
        let is: Vec<bool> = app.msgs.iter().map(|m| app.is_assertion(m)).collect();
        assert_eq!(is, [true, false, true, true]);
        app.jump_assertion(true);
        assert_eq!(app.cursor, Some(10));
        app.jump_assertion(true);
        assert_eq!(app.cursor, Some(30), "the plain error is skipped");
        app.jump_assertion(true);
        app.jump_assertion(false);
        assert_eq!(app.cursor, Some(30));
        app.jump_assertion(true);
        app.jump_assertion(true);
        assert!(
            app.log
                .last()
                .unwrap()
                .contains("no more assertion failures"),
            "{:?}",
            app.log
        );
        app.msg_assert_only = true;
        assert_eq!(app.visible_msgs(), [0, 2, 3]);
        // the ruler shows a diamond for each, in its own colour
        app.msg_assert_only = false;
        let ctx = egui::Context::default();
        for _ in 0..4 {
            frame(&ctx, &mut app, vec![]);
        }
        let out = frame_out(&ctx, &mut app);
        let diamonds = out
            .shapes
            .iter()
            .filter(|c| matches!(&c.shape, egui::Shape::Path(p) if p.points.len() == 4 && p.fill == Color32::from_rgb(255, 70, 160)))
            .count();
        assert_eq!(diamonds, 3, "three assertion failures, not the plain error");
        // and the v key does the same as the command
        app.cursor = None;
        frame(&ctx, &mut app, key_event(Key::V, Modifiers::NONE));
        assert_eq!(app.cursor, Some(10));
    }

    #[test]
    fn a_new_design_or_run_forgets_the_old_coverage() {
        let (json, _) = crate::testutil::assert_run();
        let mut app = with_dump();
        app.exec(&format!("coverage open {{{json}}}"));
        wait_cov(&mut app);
        assert!(!app.cov_fail_names.is_empty());
        app.exec(&format!("open {{{}}}", crate::testutil::units_dump()));
        assert!(app.cov.is_none() && app.cov_fail_names.is_empty());
    }

    #[test]
    fn a_run_that_ends_before_the_swap_still_has_its_results_loaded() {
        let (json, _) = crate::testutil::assert_run();
        let file = std::path::Path::new(&json).with_file_name("fast-run.json");
        let _ = std::fs::remove_file(&file);
        let l = Launch {
            args: vec![crate::testutil::long_design()],
            interactive: false,
        };
        let spawned = spawn_sim(&l).unwrap();
        let mut app = with_dump();
        app.cov_path = Some(file.clone());
        // the restart begins; the new run ends and writes its file; only then is it swapped in
        app.restart_started = Some(std::time::SystemTime::now());
        std::thread::sleep(std::time::Duration::from_millis(300)); // (longer than the clock's grain and the slack)
        std::fs::copy(&json, &file).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Ok(spawned)).unwrap();
        app.restarting = Some(rx);
        app.finish_restart();
        app.poll();
        wait_cov(&mut app);
        assert!(app.cov.is_some(), "{:?}", app.log);
        // the dump it was given is not the window's to delete (other tests share it)
        assert!(std::path::Path::new(&crate::testutil::dump()).exists());
    }

    #[test]
    fn a_half_written_file_is_read_again_when_it_is_finished_at_the_same_time_stamp() {
        let (json, _) = crate::testutil::assert_run();
        let file = std::path::Path::new(&json).with_file_name("half.json");
        let full = std::fs::read_to_string(&json).unwrap();
        std::fs::write(&file, &full[..full.len() / 2]).unwrap();
        let stamp = std::fs::metadata(&file).unwrap().modified().unwrap();
        let mut app = with_dump();
        app.cov_path = Some(file.clone());
        app.started = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        app.poll();
        wait_cov(&mut app);
        assert!(app.cov.is_none(), "half a file does not parse");
        std::fs::write(&file, &full).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        app.poll();
        wait_cov(&mut app);
        assert!(
            app.cov.is_some(),
            "the finished file has the old time but a new size"
        );
    }

    #[test]
    fn a_read_in_flight_asks_for_another_frame() {
        let mut app = with_dump();
        let (_tx, rx) = std::sync::mpsc::channel(); // never answers
        app.cov_job = Some(CovJob {
            rx,
            shown: "x".into(),
            forced: true,
        });
        let ctx = egui::Context::default();
        for _ in 0..5 {
            frame(&ctx, &mut app, vec![]); // let the start-up repaints settle
        }
        let out = frame_out(&ctx, &mut app);
        let d = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert!(d <= std::time::Duration::from_millis(100), "{d:?}");
    }

    #[test]
    fn the_code_tab_lists_the_emptiest_scope_first_and_the_tabs_carry_counts() {
        let mut app = with_dump();
        let scope = |name: &str, covered| cov::Scope {
            name: name.into(),
            unit: "u".into(),
            kind: "instance".into(),
            statement: cov::Ratio(covered, 10),
            branch: cov::Ratio::default(),
            toggle: cov::Ratio::default(),
            holes: vec![],
        };
        app.cov = Some(cov::Cov {
            assertions: vec![cov::Assertion {
                name: "p".into(),
                kind: "assert".into(),
                file: "f.sv".into(),
                line: 1,
                pass: 1,
                fail: 3,
            }],
            code: Some(cov::Code {
                kinds: vec!["statement".into()],
                statement: cov::Ratio(9, 20),
                scopes: vec![scope("s_full", 9), scope("s_empty", 0), scope("s_none", 10)],
                ..Default::default()
            }),
            ..Default::default()
        });
        app.show_cov = true;
        app.cov_ui.tab = covui::Tab::Code;
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let text = shape_text(&frame_out(&ctx, &mut app));
        let at = |n: &str| text.find(n).unwrap_or(usize::MAX);
        assert!(
            at("s_empty") < at("s_full") && at("s_full") < at("s_none"),
            "{text}"
        );
        assert!(text.contains("Assertions (1, 1 failing)"), "{text}");
        assert!(text.contains("Code (45%)"), "{text}");
    }

    #[test]
    fn long_coverage_lists_stop_at_a_limit() {
        let mut app = with_dump();
        let group = |i: usize| cov::Group {
            name: format!("g{i}"),
            samples: 1,
            coverpoints: vec![],
            bins: vec![],
        };
        let scope = |i: usize| cov::Scope {
            name: format!("s{i}"),
            unit: "u".into(),
            kind: "instance".into(),
            statement: cov::Ratio(1, 2),
            branch: cov::Ratio::default(),
            toggle: cov::Ratio::default(),
            holes: vec![],
        };
        let assertion = |i: usize| cov::Assertion {
            name: format!("a{i}"),
            kind: "assert".into(),
            file: "f.sv".into(),
            line: 1,
            pass: 1,
            fail: 0,
        };
        app.cov = Some(cov::Cov {
            assertions: (0..2500).map(assertion).collect(),
            groups: (0..2500).map(group).collect(),
            code: Some(cov::Code {
                kinds: vec!["statement".into()],
                scopes: (0..2500).map(scope).collect(),
                ..Default::default()
            }),
            ..Default::default()
        });
        app.show_cov = true;
        let ctx = egui::Context::default();
        for tab in [covui::Tab::Assertions, covui::Tab::Groups, covui::Tab::Code] {
            app.cov_ui.tab = tab;
            for _ in 0..3 {
                frame(&ctx, &mut app, vec![]);
            }
            let text = shape_text(&frame_out(&ctx, &mut app));
            assert!(
                text.contains("the first 2000 of 2500"),
                "{tab:?}: {}",
                &text[text.len().saturating_sub(300)..]
            );
            assert!(
                !text.contains("s2400 [") && !text.contains("g2400  -"),
                "{tab:?}"
            );
        }
    }

    #[test]
    fn the_assertion_rows_follow_a_new_sort_and_a_new_file() {
        let (json, _) = crate::testutil::assert_run();
        let mut app = with_dump();
        app.exec(&format!("coverage open {{{json}}}"));
        wait_cov(&mut app);
        let ctx = egui::Context::default();
        for _ in 0..4 {
            frame(&ctx, &mut app, vec![]);
        }
        let order = |app: &mut App| {
            let t = shape_text(&frame_out(&ctx, app));
            ["c_big", "c_never", "p_five", "p_ok"].map(|n| t.find(n).unwrap_or(usize::MAX))
        };
        let by_status = order(&mut app);
        assert!(
            by_status[2] < by_status[1] && by_status[1] < by_status[3],
            "failing, never hit, then ok: {by_status:?}"
        );
        app.cov_ui.sort = (2, false); // by name
        frame(&ctx, &mut app, vec![]);
        let by_name = order(&mut app);
        assert!(
            by_name[0] < by_name[1] && by_name[1] < by_name[2] && by_name[2] < by_name[3],
            "{by_name:?}"
        );
        // another file: the cached rows are not shown for it
        let empty = std::path::Path::new(&json).with_file_name("empty-cov.json");
        std::fs::write(
            &empty,
            r#"{"sim_time": 1, "assertions": [], "covergroups": []}"#,
        )
        .unwrap();
        app.exec(&format!("coverage open {{{}}}", empty.display()));
        wait_cov(&mut app);
        frame(&ctx, &mut app, vec![]);
        let text = shape_text(&frame_out(&ctx, &mut app));
        assert!(
            !text.contains("p_five") && text.contains("0 assertion sites"),
            "{text}"
        );
    }
}
