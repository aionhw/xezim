//! FST loading and value formatting. No GUI code here, so it can be tested.
use fst_reader::{FstFilter, FstHierarchyEntry, FstReader, FstSignalValue};
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;

pub struct Signal {
    pub name: String,
    pub path: String,
    pub width: u32,
    pub handle: usize,
}

#[derive(Default)]
pub struct Scope {
    pub name: String,
    pub children: Vec<Scope>,
    pub signals: Vec<usize>, // indexes into Wave::signals
}

/// One value-change list per signal, time-ordered. Values are the FST text
/// form: one char per bit ('0','1','x','z'), or the f64 as text for reals.
pub type Changes = Vec<(u64, Vec<u8>)>;

pub struct Wave {
    pub signals: Vec<Signal>,
    pub root: Scope,
    pub start: u64,
    pub end: u64,
    pub timescale_exp: i8,
    path: String,
    file_len: u64,
    cache: HashMap<usize, Changes>,
}

impl Wave {
    pub fn open(path: &str) -> Result<Wave, String> {
        let f = File::open(path).map_err(|e| format!("{path}: {e}"))?;
        let mut r = FstReader::open(BufReader::new(f)).map_err(|e| format!("{path}: {e}"))?;
        let h = r.get_header();
        let mut signals = Vec::new();
        let mut stack = vec![Scope::default()];
        r.read_hierarchy(|e| match e {
            FstHierarchyEntry::Scope { name, .. } => stack.push(Scope { name, ..Default::default() }),
            FstHierarchyEntry::UpScope => {
                if stack.len() > 1 {
                    let s = stack.pop().unwrap();
                    stack.last_mut().unwrap().children.push(s);
                }
            }
            FstHierarchyEntry::Var { name, length, handle, .. } => {
                // xezim writes vectors as `name [7:0]`; the width is shown separately.
                let name = name.split(" [").next().unwrap_or(&name).to_string();
                let mut path: Vec<&str> = stack.iter().skip(1).map(|s| s.name.as_str()).collect();
                path.push(&name);
                let path = path.join(".");
                signals.push(Signal { name, path, width: length, handle: handle.get_index() });
                stack.last_mut().unwrap().signals.push(signals.len() - 1);
            }
            _ => {}
        })
        .map_err(|e| format!("{path}: {e}"))?;
        while stack.len() > 1 {
            let s = stack.pop().unwrap();
            stack.last_mut().unwrap().children.push(s);
        }
        Ok(Wave {
            signals,
            root: stack.pop().unwrap(),
            start: h.start_time,
            end: h.end_time,
            timescale_exp: h.timescale_exponent,
            path: path.to_string(),
            file_len: std::fs::metadata(path).map_or(0, |m| m.len()),
            cache: HashMap::new(),
        })
    }

    /// Changes of signal `idx`, read from the file on first use.
    pub fn changes(&mut self, idx: usize) -> Result<&Changes, String> {
        let handle = self.signals[idx].handle;
        if !self.cache.contains_key(&handle) {
            let f = File::open(&self.path).map_err(|e| e.to_string())?;
            let mut r = FstReader::open(BufReader::new(f)).map_err(|e| e.to_string())?;
            let mut v: Changes = Vec::new();
            let filter = FstFilter::filter_signals(vec![fst_reader::FstSignalHandle::from_index(handle)]);
            r.read_signals(&filter, |t, _, val| {
                let bytes = match val {
                    FstSignalValue::String(s) => s.to_vec(),
                    FstSignalValue::Real(x) => x.to_string().into_bytes(),
                };
                v.push((t, bytes));
                Ok::<(), ()>(())
            })
            .map_err(|e| format!("{e:?}"))?;
            self.cache.insert(handle, v);
        }
        Ok(&self.cache[&handle])
    }

    /// True when the file has grown or changed since the last open/refresh.
    pub fn file_changed(&self) -> bool {
        std::fs::metadata(&self.path).map_or(false, |m| m.len() != self.file_len)
    }

    /// Live update: pick up new end time and the new changes of every loaded
    /// signal, re-reading only from each signal's last known time. The
    /// hierarchy is fixed once the dump starts, so it is not re-read.
    pub fn refresh(&mut self) -> Result<(), String> {
        let len = std::fs::metadata(&self.path).map_err(|e| e.to_string())?.len();
        let f = File::open(&self.path).map_err(|e| e.to_string())?;
        let mut r = FstReader::open(BufReader::new(f)).map_err(|e| e.to_string())?;
        let end = r.get_header().end_time;
        // One pass from the oldest "last time" among loaded signals.
        let from = self.cache.values().map(|c| c.last().map_or(0, |x| x.0)).min().unwrap_or(0);
        let handles: Vec<_> = self.cache.keys().map(|&h| fst_reader::FstSignalHandle::from_index(h)).collect();
        if !handles.is_empty() {
            let cache = &mut self.cache;
            r.read_signals(&FstFilter::new(from, end, handles), |t, h, val| {
                let bytes = match val {
                    FstSignalValue::String(s) => s.to_vec(),
                    FstSignalValue::Real(x) => x.to_string().into_bytes(),
                };
                let c = cache.get_mut(&h.get_index()).unwrap();
                // The window start re-emits the current value, and a signal
                // whose last time is later than `from` sees repeats: keep
                // only genuinely new changes.
                if c.last().map_or(true, |l| t > l.0 && l.1 != bytes) {
                    c.push((t, bytes));
                }
                Ok::<(), ()>(())
            })
            .map_err(|e| format!("{e:?}"))?;
        }
        self.end = end.max(self.end);
        self.file_len = len;
        Ok(())
    }

    pub fn time_label(&self, t: u64) -> String {
        let (unit, mul) = match self.timescale_exp {
            e if e >= 0 => ("s", 10u64.pow(e as u32)),
            -3..=-1 => ("ms", 10u64.pow((3 + self.timescale_exp) as u32)),
            -6..=-4 => ("us", 10u64.pow((6 + self.timescale_exp) as u32)),
            -9..=-7 => ("ns", 10u64.pow((9 + self.timescale_exp) as u32)),
            -12..=-10 => ("ps", 10u64.pow((12 + self.timescale_exp) as u32)),
            _ => ("fs", 10u64.pow((15 + self.timescale_exp).max(0) as u32)),
        };
        format!("{}{unit}", t.saturating_mul(mul))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Radix {
    Hex,
    Bin,
    Dec,
}

/// Format a bit string ('0','1','x','z', MSB first) in `radix`.
/// Any x/z bit makes a hex digit or the whole decimal value 'x'.
pub fn format_value(bits: &[u8], radix: Radix) -> String {
    let s = String::from_utf8_lossy(bits);
    if bits.iter().any(|b| !matches!(b, b'0' | b'1' | b'x' | b'X' | b'z' | b'Z')) {
        return s.into_owned(); // real number
    }
    match radix {
        Radix::Bin => s.into_owned(),
        Radix::Hex => {
            let pad = (4 - bits.len() % 4) % 4;
            let mut padded = vec![b'0'; pad];
            padded.extend_from_slice(bits);
            padded
                .chunks(4)
                .map(|c| {
                    if c.iter().all(|b| matches!(b, b'z' | b'Z')) {
                        'z'
                    } else if c.iter().any(|b| !matches!(b, b'0' | b'1')) {
                        'x'
                    } else {
                        let v = c.iter().fold(0, |a, b| a * 2 + (b - b'0'));
                        char::from_digit(v as u32, 16).unwrap()
                    }
                })
                .collect()
        }
        Radix::Dec => {
            if bits.iter().any(|b| !matches!(b, b'0' | b'1')) {
                "x".into()
            } else if bits.len() > 128 {
                format_value(bits, Radix::Hex) // shortcut: no bignum, upgrade if wide decimals matter
            } else {
                bits.iter().fold(0u128, |a, b| a * 2 + (b - b'0') as u128).to_string()
            }
        }
    }
}

pub fn is_unknown(bits: &[u8]) -> bool {
    bits.iter().any(|b| matches!(b, b'x' | b'X' | b'z' | b'Z'))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats() {
        assert_eq!(format_value(b"10110", Radix::Hex), "16");
        assert_eq!(format_value(b"1x10", Radix::Hex), "x");
        assert_eq!(format_value(b"zzzz0001", Radix::Hex), "z1");
        assert_eq!(format_value(b"1010", Radix::Dec), "10");
        assert_eq!(format_value(b"10x0", Radix::Dec), "x");
    }
}

#[cfg(test)]
mod fst_tests {
    use super::*;
    /// Set XEZIM_WAVE_TEST_FST to a dump with a clocked 8-bit `cnt` to run this.
    #[test]
    fn reads_real_dump() {
        let Ok(p) = std::env::var("XEZIM_WAVE_TEST_FST") else { return };
        let mut w = Wave::open(&p).unwrap();
        let i = w.signals.iter().position(|s| s.name == "cnt").unwrap_or_else(|| panic!("no cnt in {:?}", w.signals.iter().map(|s| s.path.clone()).collect::<Vec<_>>()));
        let ch = w.changes(i).unwrap();
        assert!(ch.len() > 3 && ch.windows(2).all(|p| p[0].0 <= p[1].0), "{ch:?}");
        assert!(ch.last().unwrap().1.len() >= 8);
    }

    /// Point XEZIM_WAVE_TEST_LIVE_FST at a dump that is still being written.
    #[test]
    fn refresh_follows_growing_dump() {
        let Ok(p) = std::env::var("XEZIM_WAVE_TEST_LIVE_FST") else { return };
        let mut w = Wave::open(&p).unwrap();
        let i = w.signals.iter().position(|s| s.name == "cnt").unwrap();
        let n0 = w.changes(i).unwrap().len();
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(w.file_changed());
        w.refresh().unwrap();
        let ch = w.changes(i).unwrap();
        assert!(ch.len() > n0, "{n0} -> {}", ch.len());
        assert!(ch.windows(2).all(|p| p[0].0 < p[1].0), "times must be strictly increasing");
        // Same result as a fresh full read.
        let full = Wave::open(&p).unwrap().changes(i).unwrap().len();
        assert!(full >= ch.len());
    }
}
