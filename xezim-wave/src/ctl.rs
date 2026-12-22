//! Client for xezim's `--control` socket (see docs/command-line.md). A reader
//! thread turns the simulator's reply lines into messages for the UI.
use crate::model::{Radix, format_value};
#[cfg(unix)]
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(unix)]
use std::sync::mpsc::{Receiver, channel};

#[derive(Clone, Copy, PartialEq)]
pub enum State {
    Running, // also the state before the first stop
    Paused(u64),
    Finished(u64),
}

impl State {
    pub fn is_running(&self) -> bool {
        matches!(self, State::Running)
    }
    pub fn is_paused(&self) -> bool {
        matches!(self, State::Paused(_))
    }
    pub fn time(&self) -> u64 {
        match *self {
            State::Paused(t) | State::Finished(t) => t,
            State::Running => 0,
        }
    }
}

pub enum Msg {
    Paused(u64),
    Finished(u64),
    Other(String), // ready-to-print: values, errors
}

pub struct Ctl {
    #[cfg(unix)]
    stream: UnixStream,
    #[cfg(unix)]
    rx: Receiver<String>,
    pub state: State,
}

#[cfg(not(unix))]
impl Ctl {
    pub fn connect(_path: &str) -> std::io::Result<Ctl> {
        Err(std::io::Error::other("run control needs a Unix socket"))
    }
    fn send(&mut self, _line: String) -> Result<(), String> {
        Err("run control is not available here".into())
    }
    pub fn poll(&mut self) -> Vec<Msg> {
        vec![]
    }
}

#[cfg(unix)]
impl Ctl {
    pub fn connect(path: &str) -> std::io::Result<Ctl> {
        let stream = UnixStream::connect(path)?;
        let (tx, rx) = channel();
        let reader = BufReader::new(stream.try_clone()?);
        std::thread::spawn(move || {
            for l in reader.lines().map_while(Result::ok) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        Ok(Ctl {
            stream,
            rx,
            state: State::Running,
        })
    }

    fn send(&mut self, line: String) -> Result<(), String> {
        writeln!(self.stream, "{line}").map_err(|e| format!("simulation connection lost: {e}"))
    }
}

impl Ctl {
    /// Resume for `ticks` (None: to the end).
    pub fn run(&mut self, ticks: Option<u64>) -> Result<(), String> {
        match self.state {
            State::Paused(_) => {}
            State::Running => return Err("the simulation is still running".into()),
            State::Finished(_) => return Err("the simulation has finished".into()),
        }
        self.send(ticks.map_or("run -all".into(), |t| format!("run {t}")))?;
        self.state = State::Running;
        Ok(())
    }

    pub fn examine(&mut self, path: &str) -> Result<(), String> {
        self.send(format!("examine {path}"))
    }
}

#[cfg(unix)]
impl Ctl {
    /// Drain what the simulator has said since the last call.
    pub fn poll(&mut self) -> Vec<Msg> {
        let mut out = vec![];
        while let Ok(l) = self.rx.try_recv() {
            let mut w = l.splitn(3, ' ');
            out.push(match (w.next(), w.next(), w.next()) {
                (Some("paused"), Some(t), _) if t.parse::<u64>().is_ok() => {
                    let t = t.parse().unwrap();
                    self.state = State::Paused(t);
                    Msg::Paused(t)
                }
                (Some("finished"), Some(t), _) if t.parse::<u64>().is_ok() => {
                    let t = t.parse().unwrap();
                    self.state = State::Finished(t);
                    Msg::Finished(t)
                }
                (Some("value"), Some(name), Some(bits)) => Msg::Other(format!(
                    "{name} = {}",
                    format_value(bits.as_bytes(), Radix::Hex)
                )),
                (Some("time"), Some(t), _) => Msg::Other(format!("time {t}")),
                _ => Msg::Other(l),
            });
        }
        out
    }
}
