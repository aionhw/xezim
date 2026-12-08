//! FST loading and value formatting. No GUI code here, so it can be tested.
use fst_reader::{FstFilter, FstHierarchyEntry, FstReader, FstScopeType, FstSignalValue};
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
    pub design: bool, // a module, interface, program or generate: hardware, not a task, class or package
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
    loaded_to: u64, // end time the loaded signals are complete to; a refresh reads from here
    cache: HashMap<usize, Changes>,
}

impl Wave {
    /// Up to `max` signals worth showing first: those of hardware scopes below the top
    /// (the design under test, interfaces), then the top's own signals. Skips tasks,
    /// classes and packages, so a UVM testbench does not open on its library variables.
    pub fn initial_signals(&self, max: usize) -> Vec<usize> {
        fn walk(s: &Scope, depth: usize, deep: &mut Vec<usize>, top: &mut Vec<usize>) {
            if depth > 0 && !s.design {
                return;
            }
            if depth >= 2 {
                deep.extend(&s.signals);
            } else if depth == 1 {
                top.extend(&s.signals);
            }
            for c in &s.children {
                walk(c, depth + 1, deep, top);
            }
        }
        let (mut deep, mut top) = (vec![], vec![]);
        walk(&self.root, 0, &mut deep, &mut top);
        deep.extend(top);
        deep.truncate(max);
        deep
    }

    pub fn open(path: &str) -> Result<Wave, String> {
        let f = File::open(path).map_err(|e| format!("{path}: {e}"))?;
        let mut r = FstReader::open(BufReader::new(f)).map_err(|e| format!("{path}: {e}"))?;
        let h = r.get_header();
        let mut signals = Vec::new();
        let mut stack = vec![Scope::default()];
        r.read_hierarchy(|e| match e {
            FstHierarchyEntry::Scope { name, tpe, .. } => stack.push(Scope {
                name,
                design: matches!(
                    tpe,
                    FstScopeType::Module
                        | FstScopeType::Interface
                        | FstScopeType::Program
                        | FstScopeType::Generate
                        | FstScopeType::Begin
                ),
                ..Default::default()
            }),
            FstHierarchyEntry::UpScope => {
                if stack.len() > 1 {
                    let s = stack.pop().unwrap();
                    stack.last_mut().unwrap().children.push(s);
                }
            }
            FstHierarchyEntry::Var {
                name,
                length,
                handle,
                ..
            } => {
                // xezim writes vectors as `name [7:0]`; the width is shown separately.
                let name = name.split(" [").next().unwrap_or(&name).to_string();
                let mut path: Vec<&str> = stack.iter().skip(1).map(|s| s.name.as_str()).collect();
                path.push(&name);
                let path = path.join(".");
                signals.push(Signal {
                    name,
                    path,
                    width: length,
                    handle: handle.get_index(),
                });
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
            loaded_to: h.end_time,
            cache: HashMap::new(),
        })
    }

    /// Load the changes of every signal in `idxs` that is not loaded yet, in one
    /// pass over the file.
    pub fn ensure(&mut self, idxs: &[usize]) -> Result<(), String> {
        let mut missing: Vec<usize> = idxs
            .iter()
            .map(|&i| self.signals[i].handle)
            .filter(|h| !self.cache.contains_key(h))
            .collect();
        missing.sort_unstable();
        missing.dedup();
        if missing.is_empty() {
            return Ok(());
        }
        let f = File::open(&self.path).map_err(|e| e.to_string())?;
        let mut r = FstReader::open(BufReader::new(f)).map_err(|e| e.to_string())?;
        let mut loaded: HashMap<usize, Changes> =
            missing.iter().map(|&h| (h, Vec::new())).collect();
        let filter = FstFilter::filter_signals(
            missing
                .iter()
                .map(|&h| fst_reader::FstSignalHandle::from_index(h))
                .collect(),
        );
        r.read_signals(&filter, |t, h, val| {
            let bytes = match val {
                FstSignalValue::String(s) => s.to_vec(),
                FstSignalValue::Real(x) => x.to_string().into_bytes(),
            };
            loaded.get_mut(&h.get_index()).unwrap().push((t, bytes));
            Ok::<(), ()>(())
        })
        .map_err(|e| format!("{e:?}"))?;
        self.cache.extend(loaded);
        Ok(())
    }

    /// Changes of signal `idx`, read from the file on first use.
    pub fn changes(&mut self, idx: usize) -> Result<&Changes, String> {
        self.ensure(&[idx])?;
        Ok(&self.cache[&self.signals[idx].handle])
    }

    /// True when the file has grown or changed since the last open/refresh.
    pub fn file_changed(&self) -> bool {
        std::fs::metadata(&self.path).map_or(false, |m| m.len() != self.file_len)
    }

    /// Live update: pick up new end time and the new changes of every loaded
    /// signal, re-reading only from each signal's last known time. The
    /// hierarchy is fixed once the dump starts, so it is not re-read.
    pub fn refresh(&mut self) -> Result<(), String> {
        let len = std::fs::metadata(&self.path)
            .map_err(|e| e.to_string())?
            .len();
        let f = File::open(&self.path).map_err(|e| e.to_string())?;
        let mut r = FstReader::open(BufReader::new(f)).map_err(|e| e.to_string())?;
        let end = r.get_header().end_time;
        // From where the last refresh stopped, not from each signal's own last change:
        // a signal that went quiet early would otherwise pin this to time 0.
        let from = self.loaded_to;
        let handles: Vec<_> = self
            .cache
            .keys()
            .map(|&h| fst_reader::FstSignalHandle::from_index(h))
            .collect();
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
        self.loaded_to = end;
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

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Radix {
    Hex,
    Bin,
    Dec,
    Signed, // two's complement decimal
    Octal,
    Ascii,
    Named(u8), // a `radix define` mapping: an index into View::defs
}

/// Format a bit string ('0','1','x','z', MSB first) in `radix`.
/// Any x/z bit makes a hex digit or the whole decimal value 'x'.
pub fn format_value(bits: &[u8], radix: Radix) -> String {
    let s = String::from_utf8_lossy(bits);
    if bits
        .iter()
        .any(|b| !matches!(b, b'0' | b'1' | b'x' | b'X' | b'z' | b'Z'))
    {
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
        Radix::Octal => {
            let pad = (3 - bits.len() % 3) % 3;
            let mut padded = vec![b'0'; pad];
            padded.extend_from_slice(bits);
            padded
                .chunks(3)
                .map(|c| {
                    if c.iter().all(|b| matches!(b, b'z' | b'Z')) {
                        'z'
                    } else if c.iter().any(|b| !matches!(b, b'0' | b'1')) {
                        'x'
                    } else {
                        char::from_digit(c.iter().fold(0, |a, b| a * 2 + (b - b'0')) as u32, 8)
                            .unwrap()
                    }
                })
                .collect()
        }
        Radix::Signed => {
            if bits.iter().any(|b| !matches!(b, b'0' | b'1')) {
                "x".into()
            } else if bits.len() > 128 {
                format_value(bits, Radix::Hex)
            } else {
                let u = bits.iter().fold(0u128, |a, b| a * 2 + (b - b'0') as u128);
                let n = bits.len() as u32;
                // sign-extend from bit n-1
                let v = if bits[0] == b'1' && n < 128 {
                    (u as i128) - (1i128 << n)
                } else {
                    u as i128
                };
                v.to_string()
            }
        }
        Radix::Ascii => {
            let pad = (8 - bits.len() % 8) % 8;
            let mut padded = vec![b'0'; pad];
            padded.extend_from_slice(bits);
            let chars: Vec<char> = padded
                .chunks(8)
                .map(|c| {
                    if c.iter().any(|b| !matches!(b, b'0' | b'1')) {
                        '?'
                    } else {
                        match c.iter().fold(0u32, |a, b| a * 2 + (b - b'0') as u32) {
                            0 => '\0',
                            v @ 0x20..=0x7e => v as u8 as char,
                            _ => '.',
                        }
                    }
                })
                .collect();
            let t: String = chars
                .into_iter()
                .skip_while(|c| *c == '\0')
                .map(|c| if c == '\0' { '.' } else { c })
                .collect();
            if t.is_empty() { ".".into() } else { t }
        }
        Radix::Named(_) => format_value(bits, Radix::Hex), // the caller maps names; this is the fallback
        Radix::Dec => {
            if bits.iter().any(|b| !matches!(b, b'0' | b'1')) {
                "x".into()
            } else if bits.len() > 128 {
                format_value(bits, Radix::Hex) // shortcut: no bignum, upgrade if wide decimals matter
            } else {
                bits.iter()
                    .fold(0u128, |a, b| a * 2 + (b - b'0') as u128)
                    .to_string()
            }
        }
    }
}

/// Time of the next (`forward`) or previous change strictly after/before `here`.
pub fn step_change(ch: &Changes, here: u64, forward: bool) -> Option<u64> {
    if forward {
        ch.get(ch.partition_point(|c| c.0 <= here)).map(|c| c.0)
    } else {
        ch.partition_point(|c| c.0 < here)
            .checked_sub(1)
            .map(|k| ch[k].0)
    }
}

/// Next/previous rising (`rising`) or falling edge of a 1-bit signal after/before `here`.
/// x/z count as neither level, so 0 -> x is not an edge.
pub fn step_edge(ch: &Changes, here: u64, forward: bool, rising: bool) -> Option<u64> {
    let (to, from) = if rising { (b'1', b'0') } else { (b'0', b'1') };
    let one_bit = |k: usize| ch[k].1.len() == 1; // a bus has no rising or falling edge
    let edge = |k: usize| {
        k > 0
            && one_bit(k)
            && one_bit(k - 1)
            && ch[k].1.first() == Some(&to)
            && ch[k - 1].1.first() == Some(&from)
    };
    if forward {
        (ch.partition_point(|c| c.0 <= here)..ch.len())
            .find(|&k| edge(k))
            .map(|k| ch[k].0)
    } else {
        (0..ch.partition_point(|c| c.0 < here))
            .rev()
            .find(|&k| edge(k))
            .map(|k| ch[k].0)
    }
}

/// Parse a user-typed value into a bit string of `width` bits (MSB first, 0/1/x/z).
/// `0x..`/`h..` is hex, `0b..`/`b..` binary, `0d..`/`d..` decimal; with no prefix `radix`
/// decides. An error when it does not fit.
pub fn parse_value(s: &str, radix: Radix, width: usize) -> Result<Vec<u8>, String> {
    let s = s.trim().to_lowercase().replace('_', "");
    let (radix, digits) = if let Some(r) = s.strip_prefix("0x").or(s.strip_prefix('h')) {
        (Radix::Hex, r.to_string())
    } else if let Some(r) = s.strip_prefix("0b").or(s.strip_prefix('b')) {
        (Radix::Bin, r.to_string())
    } else if let Some(r) = s.strip_prefix("0d").or(s.strip_prefix('d')) {
        (Radix::Dec, r.to_string())
    } else {
        (radix, s.clone())
    };
    if digits.is_empty() {
        return Err("empty value".into());
    }
    let radix = match radix {
        Radix::Signed => Radix::Dec,
        Radix::Ascii | Radix::Named(_) => Radix::Hex,
        r => r,
    };
    let mut bits: Vec<u8> = match radix {
        Radix::Bin => digits.bytes().collect(),
        Radix::Octal => digits
            .chars()
            .flat_map(|c| match c {
                'x' | 'z' => vec![c as u8; 3],
                c => match c.to_digit(8) {
                    Some(v) => format!("{v:03b}").into_bytes(),
                    None => vec![b'?'; 3],
                },
            })
            .collect(),
        Radix::Hex => digits
            .chars()
            .flat_map(|c| match c {
                'x' | 'z' => vec![c as u8; 4],
                c => match c.to_digit(16) {
                    Some(v) => format!("{v:04b}").into_bytes(),
                    None => vec![b'?'; 4],
                },
            })
            .collect(),
        _ => {
            let v: u128 = digits
                .parse()
                .map_err(|_| format!("'{digits}' is not a decimal number"))?;
            format!("{v:b}").into_bytes()
        }
    };
    if bits.iter().any(|b| !matches!(b, b'0' | b'1' | b'x' | b'z')) {
        return Err(format!("'{s}' has a digit that is not valid here"));
    }
    if bits.len() > width {
        let (extra, keep) = bits.split_at(bits.len() - width);
        if extra.iter().any(|&b| b != b'0') {
            return Err(format!("'{s}' does not fit in {width} bits"));
        }
        bits = keep.to_vec();
    }
    let mut out = vec![b'0'; width - bits.len()];
    out.extend(bits);
    Ok(out)
}

/// Time of the next (`forward`) or previous change after/before `here` to exactly `bits`.
pub fn find_value(ch: &Changes, here: u64, forward: bool, bits: &[u8]) -> Option<u64> {
    let hit = |k: usize| ch[k].1.eq_ignore_ascii_case(bits);
    if forward {
        (ch.partition_point(|c| c.0 <= here)..ch.len())
            .find(|&k| hit(k))
            .map(|k| ch[k].0)
    } else {
        (0..ch.partition_point(|c| c.0 < here))
            .rev()
            .find(|&k| hit(k))
            .map(|k| ch[k].0)
    }
}

/// A bus value as a number, for the analog view. None for x/z, reals and over 128 bits.
pub fn as_number(bits: &[u8]) -> Option<f64> {
    if bits.is_empty() || bits.len() > 128 || bits.iter().any(|b| !matches!(b, b'0' | b'1')) {
        return None;
    }
    Some(bits.iter().fold(0u128, |a, b| a * 2 + (b - b'0') as u128) as f64)
}

pub fn is_unknown(bits: &[u8]) -> bool {
    bits.iter().any(|b| matches!(b, b'x' | b'X' | b'z' | b'Z'))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steps_between_changes() {
        let ch: Changes = vec![(0, b"0".to_vec()), (5, b"1".to_vec()), (15, b"0".to_vec())];
        assert_eq!(step_change(&ch, 0, true), Some(5));
        assert_eq!(step_change(&ch, 5, true), Some(15));
        assert_eq!(step_change(&ch, 7, true), Some(15));
        assert_eq!(step_change(&ch, 15, true), None);
        assert_eq!(step_change(&ch, 15, false), Some(5));
        assert_eq!(step_change(&ch, 5, false), Some(0));
        assert_eq!(step_change(&ch, 0, false), None);
    }

    #[test]
    fn steps_between_edges() {
        let v = |t: u64, b: &[u8]| (t, b.to_vec());
        let ch: Changes = vec![
            v(0, b"0"),
            v(5, b"1"),
            v(15, b"0"),
            v(25, b"1"),
            v(30, b"x"),
            v(35, b"1"),
        ];
        assert_eq!(step_edge(&ch, 0, true, true), Some(5));
        assert_eq!(step_edge(&ch, 5, true, true), Some(25));
        assert_eq!(step_edge(&ch, 25, true, true), None); // x -> 1 is no edge
        assert_eq!(step_edge(&ch, 0, true, false), Some(15));
        assert_eq!(step_edge(&ch, 40, false, true), Some(25));
        assert_eq!(step_edge(&ch, 25, false, false), Some(15));
        assert_eq!(step_edge(&ch, 5, false, true), None);
        let bus: Changes = vec![(0, b"01".to_vec()), (5, b"10".to_vec())];
        assert_eq!(step_edge(&bus, 0, true, true), None); // top bit 0 -> 1 on a bus is no edge
    }

    #[test]
    fn initial_signals_prefer_hardware_below_the_top() {
        let sc = |name: &str, design: bool, signals: Vec<usize>, children: Vec<Scope>| Scope {
            name: name.into(),
            design,
            signals,
            children,
        };
        let w = Wave {
            signals: vec![],
            root: sc(
                "",
                true,
                vec![],
                vec![sc(
                    "tb",
                    true,
                    vec![0, 1],
                    vec![
                        sc("dut", true, vec![2, 3], vec![]),
                        sc("uvm_pkg_like", false, vec![4, 5], vec![]),
                        sc("vif", true, vec![6], vec![]),
                    ],
                )],
            ),
            start: 0,
            end: 0,
            timescale_exp: -9,
            path: String::new(),
            file_len: 0,
            loaded_to: 0,
            cache: HashMap::new(),
        };
        assert_eq!(w.initial_signals(32), vec![2, 3, 6, 0, 1]); // the design, then the top's own
        assert_eq!(w.initial_signals(2), vec![2, 3]);
    }

    #[test]
    fn values_parse_and_are_found() {
        assert_eq!(parse_value("0x40", Radix::Dec, 8).unwrap(), b"01000000");
        assert_eq!(parse_value("40", Radix::Hex, 8).unwrap(), b"01000000");
        assert_eq!(parse_value("64", Radix::Dec, 8).unwrap(), b"01000000");
        assert_eq!(parse_value("b101", Radix::Hex, 4).unwrap(), b"0101");
        assert_eq!(parse_value("xz", Radix::Hex, 8).unwrap(), b"xxxxzzzz");
        assert!(parse_value("1ff", Radix::Hex, 8).is_err()); // does not fit
        assert!(parse_value("g", Radix::Hex, 8).is_err());
        assert!(parse_value("", Radix::Hex, 8).is_err());
        let v = |t: u64, b: &str| (t, b.as_bytes().to_vec());
        let ch: Changes = vec![v(0, "00"), v(5, "01"), v(9, "10"), v(15, "01"), v(20, "11")];
        assert_eq!(find_value(&ch, 0, true, b"01"), Some(5));
        assert_eq!(find_value(&ch, 5, true, b"01"), Some(15));
        assert_eq!(find_value(&ch, 15, true, b"01"), None);
        assert_eq!(find_value(&ch, 15, false, b"01"), Some(5));
        assert_eq!(find_value(&ch, 99, false, b"11"), Some(20));
        assert_eq!(as_number(b"0101"), Some(5.0));
        assert_eq!(as_number(b"01x1"), None);
    }

    #[test]
    fn more_radixes() {
        assert_eq!(format_value(b"11111110", Radix::Signed), "-2");
        assert_eq!(format_value(b"01111110", Radix::Signed), "126");
        assert_eq!(format_value(b"1", Radix::Signed), "-1");
        assert_eq!(format_value(b"x1", Radix::Signed), "x");
        assert_eq!(format_value(b"11111111", Radix::Octal), "377");
        assert_eq!(format_value(b"1xx", Radix::Octal), "x");
        assert_eq!(format_value(b"0100000101000010", Radix::Ascii), "AB");
        assert_eq!(format_value(b"0000000001000001", Radix::Ascii), "A"); // leading NULs dropped
        assert_eq!(format_value(b"00000000", Radix::Ascii), ".");
        assert_eq!(format_value(b"00000001", Radix::Ascii), ".");
        assert_eq!(parse_value("377", Radix::Octal, 8).unwrap(), b"11111111");
        assert_eq!(parse_value("-0", Radix::Signed, 8).is_err(), true);
    }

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
        let Ok(p) = std::env::var("XEZIM_WAVE_TEST_FST") else {
            return;
        };
        let mut w = Wave::open(&p).unwrap();
        let i = w
            .signals
            .iter()
            .position(|s| s.name == "cnt")
            .unwrap_or_else(|| {
                panic!(
                    "no cnt in {:?}",
                    w.signals.iter().map(|s| s.path.clone()).collect::<Vec<_>>()
                )
            });
        let ch = w.changes(i).unwrap();
        assert!(
            ch.len() > 3 && ch.windows(2).all(|p| p[0].0 <= p[1].0),
            "{ch:?}"
        );
        assert!(ch.last().unwrap().1.len() >= 8);
    }

    /// Point XEZIM_WAVE_TEST_LIVE_FST at a dump that is still being written.
    #[test]
    fn refresh_follows_growing_dump() {
        let Ok(p) = std::env::var("XEZIM_WAVE_TEST_LIVE_FST") else {
            return;
        };
        let mut w = Wave::open(&p).unwrap();
        let i = w.signals.iter().position(|s| s.name == "cnt").unwrap();
        let n0 = w.changes(i).unwrap().len();
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(w.file_changed());
        w.refresh().unwrap();
        let ch = w.changes(i).unwrap();
        assert!(ch.len() > n0, "{n0} -> {}", ch.len());
        assert!(
            ch.windows(2).all(|p| p[0].0 < p[1].0),
            "times must be strictly increasing"
        );
        // Same result as a fresh full read.
        let full = Wave::open(&p).unwrap().changes(i).unwrap().len();
        assert!(full >= ch.len());
    }
}
