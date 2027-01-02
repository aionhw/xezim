//! `--control <socket>`: run control over a Unix socket, for the xezim-wave
//! console. The simulator listens, accepts one client, and stops at the end of
//! a time slot (the safe point `--save-at` uses) to take line commands:
//!
//! ```text
//! run <ticks>      resume; stop again at the end of the last slot <= now + ticks
//! run -all         resume to the end of the simulation
//! time             -> time <ticks>
//! examine <name>   -> value <name> <bits>   (the FST text form: 0/1/x/z per bit)
//! quit             detach; the simulation runs on to its end
//! ```
//!
//! It answers `paused <ticks>` on each stop and `finished <ticks>` when the
//! simulation ends. Times are simulation ticks, the same units as the FST dump.
//! The first stop is at the end of the time-0 slot.

use super::Simulator;
use std::sync::Mutex;

static CONTROL_PATH: Mutex<Option<String>> = Mutex::new(None);

pub fn set_control(path: Option<String>) {
    *CONTROL_PATH.lock().unwrap() = path;
}

#[cfg(unix)]
pub(super) struct Control {
    reader: std::io::BufReader<std::os::unix::net::UnixStream>,
    /// Stop when time would move past this tick.
    pause_at: u64,
}

#[cfg(not(unix))]
pub(super) struct Control;

#[cfg(unix)]
impl Control {
    fn say(&mut self, line: String) {
        use std::io::Write;
        let _ = writeln!(self.reader.get_mut(), "{line}");
    }
}

#[cfg(unix)]
impl Simulator {
    /// Listen on the `--control` socket and wait for the client, before time 0.
    pub(super) fn control_start(&mut self) {
        let Some(path) = CONTROL_PATH.lock().unwrap().clone() else {
            return;
        };
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let accepted = std::os::unix::net::UnixListener::bind(&path).and_then(|listener| {
            let original = std::fs::symlink_metadata(&path).ok();
            let result = listener.accept();
            if let Some(original) = original
                && std::fs::symlink_metadata(&path).is_ok_and(|current| {
                    current.file_type().is_socket()
                        && current.dev() == original.dev()
                        && current.ino() == original.ino()
                })
            {
                let _ = std::fs::remove_file(&path);
            }
            result
        });
        match accepted {
            Ok((stream, _)) => {
                let pause_at = self.time;
                self.control = Some(Control {
                    reader: std::io::BufReader::new(stream),
                    pause_at,
                });
            }
            Err(e) => {
                eprintln!("Error: --control {path}: {e}");
                std::process::exit(1);
            }
        }
    }

    /// At the end of a slot, before time moves to `next_time`: stop for commands
    /// when the client's run window is over.
    pub(super) fn control_serve(&mut self, next_time: u64) {
        use std::io::{BufRead, Read};

        const MAX_COMMAND_BYTES: usize = 4096;
        let Some(mut c) = self.control.take() else {
            return;
        };
        if next_time <= c.pause_at {
            self.control = Some(c);
            return;
        }
        // Make the dump readable up to here before the client looks at it.
        if let Some(w) = self.fst_writer.as_mut() {
            w.flush();
        }
        c.say(format!("paused {}", self.time));
        let mut line = String::new();
        loop {
            line.clear();
            let mut command = (&mut c.reader).take((MAX_COMMAND_BYTES + 1) as u64);
            match command.read_line(&mut line) {
                Ok(n) if n > MAX_COMMAND_BYTES => {
                    c.say("error command exceeds 4096 bytes".into());
                    return;
                }
                Ok(_) if line.ends_with('\n') => {}
                _ => return,
            }
            let mut w = line.split_whitespace();
            match (w.next(), w.next()) {
                (Some("run"), Some("-all")) => c.pause_at = u64::MAX,
                (Some("run"), Some(n)) => match n.parse::<u64>() {
                    Ok(n) => c.pause_at = self.time.saturating_add(n),
                    Err(_) => {
                        c.say(format!("error bad run time '{n}'"));
                        continue;
                    }
                },
                (Some("time"), _) => {
                    c.say(format!("time {}", self.time));
                    continue;
                }
                (Some("examine"), Some(name)) => {
                    // The dump names signals from the top module (`top.u1.x`); the
                    // simulator's own names omit it (`u1.x`, or `x`). Strip that one
                    // prefix only, so a wrong scope never lands on another signal.
                    let asked = name; // the reply names the signal as the client did
                    let top = format!("{}.", self.module.name);
                    let name = if self.lookup_signal_value(name).is_none() {
                        name.strip_prefix(top.as_str()).unwrap_or(name)
                    } else {
                        name
                    };
                    let reply = match self.lookup_signal_value(name) {
                        Some(v) => {
                            let width = if self.lookup_signal_real(name) {
                                0
                            } else {
                                self.lookup_signal_width(name).unwrap_or(v.width)
                            };
                            format!(
                                "value {asked} {}",
                                String::from_utf8_lossy(
                                    &crate::compiler::fst_sink::fst_format_declared_value(
                                        &v, width
                                    )
                                )
                            )
                        }
                        None => format!("error no signal '{asked}'"),
                    };
                    c.say(reply);
                    continue;
                }
                (Some("quit"), _) => return,
                _ => {
                    c.say("error commands: run <ticks>|-all, time, examine <name>, quit".into());
                    continue;
                }
            }
            // The next event may still lie beyond the newly requested
            // deadline. Stay paused until a command covers that slot.
            if next_time <= c.pause_at {
                break;
            }
            c.say(format!("paused {}", self.time));
        }
        self.control = Some(c);
    }

    /// The simulation ended: tell the client.
    pub(super) fn control_finished(&mut self) {
        if let Some(mut c) = self.control.take() {
            c.say(format!("finished {}", self.time));
        }
    }
}

#[cfg(not(unix))]
impl Simulator {
    pub(super) fn control_start(&mut self) {
        if CONTROL_PATH.lock().unwrap().is_some() {
            eprintln!("Error: --control needs a Unix socket and is not available on this platform");
            std::process::exit(1);
        }
    }
    pub(super) fn control_serve(&mut self, _next_time: u64) {}
    pub(super) fn control_finished(&mut self) {}
}
