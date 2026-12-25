//! `$log`, `$nolog`, `$key` and `$nokey` (IEEE 1800-2023 D.5, D.7).
use super::*;
use std::fs::File;
use std::io::{LineWriter, Write};

/// The log file of `$log`: a copy of the text printed to standard output.
pub(super) struct SessionLog {
    file: LineWriter<File>,
    on: bool,
}

impl SessionLog {
    pub(super) fn copy(&mut self, text: &str) {
        if self.on {
            // The bytes of the output: a character stands for one byte.
            let bytes: Vec<u8> = text.chars().map(|c| c as u32 as u8).collect();
            // A write error shows as a truncated file, as for the dumps.
            let _ = self.file.write_all(&bytes);
        }
    }
}

impl Simulator {
    pub(super) fn session_file_task(&mut self, name: &str, args: &[Expression]) {
        let path = args
            .first()
            .filter(|a| !matches!(a.kind, ExprKind::Empty))
            .map(|a| self.system_string_arg(a));
        let file = match path.as_deref().map(|p| (p, File::create(p))) {
            Some((p, Err(e))) => {
                self.emit_severity_text("Error", &format!("{name}: cannot create '{p}': {e}"));
                return;
            }
            Some((_, Ok(f))) => Some(f),
            None => None,
        };
        match (name, file) {
            ("$log", Some(file)) => {
                self.session_log = Some(Box::new(SessionLog {
                    file: LineWriter::new(file),
                    on: true,
                }));
            }
            ("$log" | "$nolog", _) => match &mut self.session_log {
                Some(log) => {
                    log.on = name == "$log";
                    let _ = log.file.flush();
                }
                None => {
                    let msg = format!("Warning: {name} ignored — no $log(\"<file>\") opened a log file");
                    self.warn_system_task_once(name, &msg);
                }
            },
            // The key file records what is typed in interactive mode, which
            // xezim does not have: the file stays empty.
            (_, Some(_)) => {}
            _ => {
                let msg = format!("Warning: {name} ignored — there is no interactive mode");
                self.warn_system_task_once(name, &msg);
            }
        }
    }
}
