//! The Coverage window's contents: assertions and covers, covergroups, code coverage.

use crate::cmd::wild;
use crate::cov::{Assertion, Cov, Ratio, Status};
use eframe::egui::{self, Color32, RichText, Sense};

/// What the cached rows were made from: the filter, the sort, and which file.
pub type RowsKey = (String, (usize, bool), u64);

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    #[default]
    Assertions,
    Groups,
    Code,
}

#[derive(Default)]
pub struct CovUi {
    pub cache: Option<(RowsKey, Vec<usize>)>, // the sorted, filtered assertion rows, until something changes
    pub tab: Tab,
    pub filter: String,
    pub sort: (usize, bool), // column, descending (the default: failures first)
}

/// What a click in the window asks the app to do.
#[derive(Default, Debug, PartialEq)]
pub struct Out {
    pub open: Option<String>,         // `file:line` to show in the editor
    pub messages_for: Option<String>, // an assertion label to look up in the messages pane
    pub jump: Option<bool>,           // the cursor to the next (true) or previous failure
}

const MAX_ROWS: usize = 2000; // a Grid is not virtualised; a filter narrows a bigger list
const RED: Color32 = Color32::from_rgb(235, 90, 90);
const AMBER: Color32 = Color32::from_rgb(230, 180, 60);
const GREEN: Color32 = Color32::from_rgb(110, 200, 120);

fn status_text(s: Status) -> RichText {
    match s {
        Status::Fail => RichText::new("FAIL").color(RED).strong(),
        Status::NeverHit => RichText::new("never hit").color(AMBER),
        Status::Ok => RichText::new("ok").color(GREEN),
    }
}

fn ratio_color(r: Ratio) -> Color32 {
    match r.percent() {
        None => Color32::GRAY,
        Some(p) if p >= 100.0 => GREEN,
        Some(p) if p >= 50.0 => AMBER,
        Some(_) => RED,
    }
}

fn source_label(ui: &mut egui::Ui, text: &str, source: &str, out: &mut Out) {
    let r = ui
        .add(egui::Label::new(RichText::new(text).monospace()).sense(Sense::click()))
        .on_hover_text(format!("double-click: open {source}"));
    if r.double_clicked() {
        out.open = Some(source.to_string());
    }
}

/// The ordered rows of the assertions table: those matching the filter, sorted.
pub fn assertion_rows(cov: &Cov, filter: &str, sort: (usize, bool)) -> Vec<usize> {
    let f = filter.trim();
    let mut idx: Vec<usize> = (0..cov.assertions.len())
        .filter(|&i| {
            let a = &cov.assertions[i];
            f.is_empty() || wild(f, &a.name) || wild(f, &a.kind) || wild(f, &a.place())
        })
        .collect();
    let rank = |a: &Assertion| match a.status() {
        Status::Fail => 0,
        Status::NeverHit => 1,
        Status::Ok => 2,
    };
    idx.sort_by(|&x, &y| {
        let (a, b) = (&cov.assertions[x], &cov.assertions[y]);
        let o = match sort.0 {
            0 => rank(a).cmp(&rank(b)),
            1 => a.kind.cmp(&b.kind),
            2 => a.name.cmp(&b.name),
            3 => (&a.file, a.line).cmp(&(&b.file, b.line)),
            4 => a.pass.cmp(&b.pass),
            _ => a.fail.cmp(&b.fail),
        };
        let o = if sort.1 { o.reverse() } else { o };
        o.then(x.cmp(&y)) // ties keep the file's order
    });
    idx
}

pub fn show(ui: &mut egui::Ui, cov: &Cov, st: &mut CovUi, out: &mut Out) {
    let (pass, fails, never) = cov.counts();
    ui.horizontal_wrapped(|ui| {
        ui.label(format!(
            "{} assertion sites, {pass} passes,",
            cov.assertions.len()
        ));
        ui.label(
            RichText::new(format!("{fails} failing")).color(if fails > 0 { RED } else { GREEN }),
        );
        ui.label(
            RichText::new(format!("{never} covers never hit")).color(if never > 0 {
                AMBER
            } else {
                GREEN
            }),
        );
        ui.weak(format!("(sim time {})", cov.sim_time));
    });
    ui.horizontal(|ui| {
        ui.selectable_value(
            &mut st.tab,
            Tab::Assertions,
            if fails > 0 {
                format!("Assertions ({}, {fails} failing)", cov.assertions.len())
            } else {
                format!("Assertions ({})", cov.assertions.len())
            },
        );
        ui.selectable_value(
            &mut st.tab,
            Tab::Groups,
            format!("Covergroups ({})", cov.groups.len()),
        );
        ui.selectable_value(
            &mut st.tab,
            Tab::Code,
            match cov.code.as_ref().and_then(|c| c.statement.percent()) {
                Some(p) => format!("Code ({p:.0}%)"),
                None => "Code".into(),
            },
        );
        ui.add(
            egui::TextEdit::singleline(&mut st.filter)
                .hint_text("filter")
                .desired_width(140.0),
        );
        if ui
            .button("Copy report")
            .on_hover_text("the failures, the covers never hit and the emptiest scopes, as text")
            .clicked()
        {
            ui.ctx().copy_text(cov.report());
        }
        if fails > 0 {
            for (label, fwd) in [("◀ failure", false), ("failure ▶", true)] {
                if ui
                    .button(label)
                    .on_hover_text("move the cursor to an assertion failure (key v)")
                    .clicked()
                {
                    out.jump = Some(fwd);
                }
            }
        }
    });
    ui.separator();
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .show(ui, |ui| match st.tab {
            Tab::Assertions => assertions(ui, cov, st, out),
            Tab::Groups => groups(ui, cov, &st.filter),
            Tab::Code => code(ui, cov, &st.filter, out),
        });
}

fn assertions(ui: &mut egui::Ui, cov: &Cov, st: &mut CovUi, out: &mut Out) {
    let key: RowsKey = (st.filter.clone(), st.sort, cov.version);
    let rows = match st.cache.take() {
        Some((k, r)) if k == key => r,
        _ => assertion_rows(cov, &st.filter, st.sort),
    };
    more(ui, rows.len()); // above the list, where it is seen
    egui::Grid::new("cov-assertions")
        .striped(true)
        .spacing([14.0, 3.0])
        .show(ui, |ui| {
            for (c, title) in ["Status", "Kind", "Name", "Where", "Pass", "Fail"]
                .into_iter()
                .enumerate()
            {
                let arrow = match (st.sort.0 == c, st.sort.1) {
                    (true, false) => " ▲",
                    (true, true) => " ▼",
                    _ => "",
                };
                let r = ui.add(
                    egui::Label::new(RichText::new(format!("{title}{arrow}")).strong())
                        .sense(Sense::click()),
                );
                if r.clicked() {
                    st.sort = if st.sort.0 == c {
                        (c, !st.sort.1)
                    } else {
                        (c, false)
                    };
                }
            }
            ui.end_row();
            for &i in rows.iter().take(MAX_ROWS) {
                let a = &cov.assertions[i];
                ui.label(status_text(a.status()));
                ui.label(&a.kind);
                if a.name.is_empty() {
                    ui.weak("(unnamed)");
                } else {
                    ui.label(&a.name);
                }
                source_label(ui, &a.place(), &a.source(), out);
                ui.label(a.pass.to_string());
                ui.horizontal(|ui| {
                    // a cover's "fail" is evaluations where it did not match: not shown as a failure
                    if a.kind == "cover" {
                        ui.weak(a.fail.to_string());
                    } else {
                        ui.label(a.fail.to_string());
                    }
                    if a.status() == Status::Fail
                        && !a.name.is_empty()
                        && ui.small_button("messages").clicked()
                    {
                        out.messages_for = Some(a.name.clone());
                    }
                });
                ui.end_row();
            }
        });
    st.cache = Some((key, rows));
}

fn groups(ui: &mut egui::Ui, cov: &Cov, filter: &str) {
    let f = filter.trim();
    if cov.groups.is_empty() {
        ui.weak("no covergroup instances in this run");
    }
    let all: Vec<_> = cov
        .groups
        .iter()
        .enumerate()
        .filter(|(_, g)| f.is_empty() || wild(f, &g.name))
        .collect();
    more(ui, all.len()); // above the list, where it is seen
    for &(i, g) in all.iter().take(MAX_ROWS) {
        egui::CollapsingHeader::new(format!(
            "{}  -  {} samples, {} bins",
            g.name,
            g.samples,
            g.bins.len()
        ))
        .id_salt(("cov-group", i))
        .default_open(cov.groups.len() <= 3)
        .show(ui, |ui| {
            egui::Grid::new(("cov-bins", i))
                .striped(true)
                .spacing([14.0, 3.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Coverpoint (distinct values)").strong());
                    ui.label(RichText::new("").strong());
                    ui.end_row();
                    for (n, v) in &g.coverpoints {
                        ui.label(n);
                        ui.label(v.to_string());
                        ui.end_row();
                    }
                    ui.label(RichText::new("Bin").strong());
                    ui.label(RichText::new("Hits").strong());
                    ui.end_row();
                    for (n, v) in &g.bins {
                        ui.label(n);
                        ui.label(v.to_string());
                        ui.end_row();
                    }
                });
            ui.weak("bins that were never hit are not in the file");
        });
    }
}

fn code(ui: &mut egui::Ui, cov: &Cov, filter: &str, out: &mut Out) {
    let Some(code) = &cov.code else {
        ui.weak("no code coverage in this file: run xezim with --code-coverage");
        return;
    };
    ui.horizontal(|ui| {
        for (n, r) in [
            ("statement", code.statement),
            ("branch", code.branch),
            ("toggle", code.toggle),
            ("condition", code.condition),
        ] {
            if code.kinds.iter().any(|k| k == n) {
                ui.label(
                    RichText::new(format!("{n} {}", r.text()))
                        .color(ratio_color(r))
                        .strong(),
                );
            }
        }
    });
    let f = filter.trim();
    let mut all: Vec<_> = code
        .scopes
        .iter()
        .enumerate()
        .filter(|(_, s)| f.is_empty() || wild(f, &s.name) || wild(f, &s.unit))
        .collect();
    // the emptiest first (a scope with nothing to cover last); equal ones keep the file's order
    all.sort_by(|a, b| {
        let key = |s: &crate::cov::Scope| s.worst().percent().unwrap_or(f64::MAX);
        key(a.1).partial_cmp(&key(b.1)).unwrap()
    });
    more(ui, all.len());
    for &(i, s) in all.iter().take(MAX_ROWS) {
        let worst = s.worst();
        let kind = if s.kind.is_empty() || s.kind == "instance" {
            String::new()
        } else {
            format!(" ({})", s.kind)
        };
        let head = format!(
            "{}{kind} [{}]   stmt {}   branch {}   toggle {}   condition {}",
            s.name,
            s.unit,
            s.statement.text(),
            s.branch.text(),
            s.toggle.text(),
            s.condition.text()
        );
        egui::CollapsingHeader::new(RichText::new(head).color(ratio_color(worst)))
            .id_salt(("cov-scope", i))
            .show(ui, |ui| {
                if s.holes.is_empty() {
                    ui.weak("all listed statements, branches and condition outcomes ran");
                }
                for h in &s.holes {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("never ran").color(AMBER));
                        ui.label(&h.what);
                        let place = format!(
                            "{}:{}",
                            h.file.rsplit('/').next().unwrap_or(&h.file),
                            h.line
                        );
                        source_label(ui, &place, &format!("{}:{}", h.file, h.line), out);
                    });
                }
            });
    }
}

/// The note under a list that stopped at MAX_ROWS.
fn more(ui: &mut egui::Ui, n: usize) {
    if n > MAX_ROWS {
        ui.weak(format!(
            "the first {MAX_ROWS} of {n}: type a filter to narrow"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cov() -> Cov {
        let mk = |name: &str, kind: &str, line, pass, fail| Assertion {
            name: name.into(),
            kind: kind.into(),
            file: "/x/a.sv".into(),
            line,
            pass,
            fail,
        };
        Cov {
            assertions: vec![
                mk("ok1", "assert", 3, 10, 0),
                mk("bad", "assert", 4, 5, 2),
                mk("c_never", "cover", 5, 0, 7),
                mk("c_hit", "cover", 6, 9, 0),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn the_table_starts_with_failures_then_never_hit_and_sorts_by_a_column() {
        let c = cov();
        let names = |rows: Vec<usize>| {
            rows.iter()
                .map(|&i| c.assertions[i].name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(assertion_rows(&c, "", (0, false))),
            ["bad", "c_never", "ok1", "c_hit"]
        );
        assert_eq!(
            names(assertion_rows(&c, "", (4, true))),
            ["ok1", "c_hit", "bad", "c_never"],
            "pass, descending"
        );
        assert_eq!(
            names(assertion_rows(&c, "", (2, false))),
            ["bad", "c_hit", "c_never", "ok1"],
            "by name"
        );
        assert_eq!(
            names(assertion_rows(&c, "c_*", (0, false))),
            ["c_never", "c_hit"]
        );
        assert_eq!(
            names(assertion_rows(&c, "a.sv:4", (0, false))),
            ["bad"],
            "the place is searchable"
        );
    }
}
