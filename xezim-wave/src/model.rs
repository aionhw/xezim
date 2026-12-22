//! FST loading and value formatting. No GUI code here, so it can be tested.
use fst_reader::{FstFilter, FstHierarchyEntry, FstReader, FstScopeType, FstSignalValue};
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;

/// Which way a port points (`Implicit` and the rest show nothing).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Dir {
    #[default]
    None,
    Input,
    Output,
    InOut,
}

pub struct Signal {
    pub name: String,
    pub path: String,
    pub width: u32,
    pub handle: usize,
    pub dir: Dir,
    pub kind: &'static str, // reg, wire, logic, int, real, ...
}

/// Handles of virtual signals start here, far above any real handle.
pub const VIRT_BASE: usize = 1 << 40;

fn kind_name(t: fst_reader::FstVarType) -> &'static str {
    use fst_reader::FstVarType as T;
    match t {
        T::Reg => "reg",
        T::Wire | T::Tri | T::Wand | T::Wor | T::TriReg => "wire",
        T::Logic => "logic",
        T::Bit => "bit",
        T::Integer | T::Int | T::ShortInt | T::LongInt | T::Byte => "int",
        T::Real | T::RealTime | T::ShortReal | T::RealParameter => "real",
        T::Parameter => "param",
        T::Event => "event",
        T::Enum => "enum",
        T::Time => "time",
        T::Port => "port",
        _ => "",
    }
}

#[derive(Default)]
pub struct Scope {
    pub name: String,
    pub design: bool, // a module, interface, program or generate: hardware, not a task, class or package
    pub unit: String, // the design unit (module) this is an instance of, when the dump says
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
    pub unit_exp: Option<i8>, // the unit times are shown in; None: chosen from the timescale
    real_count: usize,        // signals before the virtual ones
    path: String,
    file_len: u64,
    loaded_to: u64, // end time the loaded signals are complete to; a refresh reads from here
    cache: HashMap<usize, Changes>,
}

fn any_unit(s: &Scope) -> bool {
    !s.unit.is_empty() || s.children.iter().any(any_unit)
}

impl Wave {
    /// Does the dump name the design unit of any scope? (Older xezim dumps do not.)
    pub fn has_units(&self) -> bool {
        any_unit(&self.root)
    }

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
            FstHierarchyEntry::Scope {
                name,
                tpe,
                component,
            } => stack.push(Scope {
                name,
                unit: component,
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
                direction,
                tpe,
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
                    dir: match direction {
                        fst_reader::FstVarDirection::Input => Dir::Input,
                        fst_reader::FstVarDirection::Output => Dir::Output,
                        fst_reader::FstVarDirection::InOut => Dir::InOut,
                        _ => Dir::None,
                    },
                    kind: kind_name(tpe),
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
        let real_count = signals.len();
        Ok(Wave {
            signals,
            root: stack.pop().unwrap(),
            start: h.start_time,
            end: h.end_time,
            timescale_exp: h.timescale_exponent,
            unit_exp: None,
            real_count,
            path: path.to_string(),
            file_len: std::fs::metadata(path).map_or(0, |m| m.len()),
            loaded_to: h.end_time,
            cache: HashMap::new(),
        })
    }

    /// A signal's changes if they are already loaded (never reads the file).
    pub fn cached(&self, idx: usize) -> Option<&Changes> {
        self.cache.get(&self.signals[idx].handle)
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

    /// True when the file is smaller than when it was read: a new run wrote over it.
    /// (shortcut: a new file that is already as long is not noticed; compare the header's
    /// date too if that ever happens.)
    pub fn file_shrunk(&self) -> bool {
        std::fs::metadata(&self.path).is_ok_and(|m| m.len() < self.file_len)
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
            .filter(|&&h| h < VIRT_BASE) // virtual signals are computed, not read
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

    /// The unit times are shown in, as the exponent n of 10^n seconds.
    pub fn display_unit_exp(&self) -> i8 {
        self.unit_exp.unwrap_or(match self.timescale_exp {
            e if e >= 0 => 0,
            -3..=-1 => -3,
            -6..=-4 => -6,
            -9..=-7 => -9,
            -12..=-10 => -12,
            _ => -15,
        })
    }

    pub fn time_label(&self, t: u64) -> String {
        let unit = self.display_unit_exp();
        let name = unit_name(unit);
        let d = self.timescale_exp as i32 - unit as i32;
        if d >= 0 {
            // the unit is finer than a tick, or equal: whole numbers
            return format!("{}{name}", (t as u128) * 10u128.pow(d as u32));
        }
        // the unit is coarser than a tick: a decimal, exactly
        let p = 10u128.pow((-d) as u32);
        let (q, r) = (t as u128 / p, t as u128 % p);
        if r == 0 {
            return format!("{q}{name}");
        }
        let frac = format!("{r:0width$}", width = (-d) as usize);
        format!("{q}.{}{name}", frac.trim_end_matches('0'))
    }

    /// Add (or replace) a computed signal. It lives beside the real ones, with its changes
    /// in the cache, so everything that draws or searches a signal works on it.
    pub fn add_virtual(&mut self, name: &str, width: u32, changes: Changes) -> usize {
        let path = format!("virtual.{name}");
        let idx = match self.signals[self.real_count..]
            .iter()
            .position(|s| s.path == path)
        {
            Some(k) => self.real_count + k,
            None => {
                let handle = VIRT_BASE + (self.signals.len() - self.real_count);
                self.signals.push(Signal {
                    name: name.to_string(),
                    path,
                    width,
                    handle,
                    dir: Dir::None,
                    kind: "virtual",
                });
                self.signals.len() - 1
            }
        };
        self.signals[idx].width = width;
        self.cache.insert(self.signals[idx].handle, changes);
        idx
    }

    /// The signals of the dump itself, without the virtual ones.
    pub fn real_signals(&self) -> &[Signal] {
        &self.signals[..self.real_count]
    }

    pub fn is_virtual(&self, idx: usize) -> bool {
        idx >= self.real_count
    }

    /// Remove a virtual signal's data. Its slot stays (row indexes must not shift) but it
    /// is emptied and renamed out of the way.
    pub fn remove_virtual(&mut self, idx: usize) {
        if self.is_virtual(idx) {
            self.cache.insert(self.signals[idx].handle, vec![]);
            self.signals[idx].path = format!("virtual-removed.{}", self.signals[idx].name);
            self.signals[idx].name = format!("(removed {})", self.signals[idx].name);
        }
    }
}

/// The frequency of a period of `ticks` ticks of 10^`ts_exp` seconds: `100MHz`, `2.5kHz`.
pub fn freq_label(ticks: u64, ts_exp: i8) -> Option<String> {
    if ticks == 0 {
        return None;
    }
    let hz = 1.0 / (ticks as f64 * 10f64.powi(ts_exp as i32));
    // Round away float noise (a 1 MHz period would otherwise read 999.99999 kHz).
    let mag = 10f64.powf(hz.log10().floor() - 11.0);
    let hz = (hz / mag).round() * mag;
    let (v, unit) = match hz {
        h if h >= 1e12 => (h / 1e12, "THz"),
        h if h >= 1e9 => (h / 1e9, "GHz"),
        h if h >= 1e6 => (h / 1e6, "MHz"),
        h if h >= 1e3 => (h / 1e3, "kHz"),
        h => (h, "Hz"),
    };
    let t = format!("{v:.3}");
    Some(format!(
        "{}{unit}",
        t.trim_end_matches('0').trim_end_matches('.')
    ))
}

pub fn unit_name(exp: i8) -> &'static str {
    match exp {
        0 => "s",
        -3 => "ms",
        -6 => "us",
        -9 => "ns",
        -12 => "ps",
        _ => "fs",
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

/// What a signal did between two times (a window `a..=b`).
#[derive(Default, Debug, PartialEq)]
pub struct Stats {
    pub changes: usize,
    pub rising: usize,
    pub period: Option<u64>, // mean time between rising edges of a 1-bit signal
    pub high: Option<f64>,   // share of the window a 1-bit signal was 1
    pub range: Option<(f64, f64)>, // lowest and highest value of a bus (when never x or z)
    pub first: Option<Vec<u8>>, // the value at `a`
    pub last: Option<Vec<u8>>, // the value at `b`
}

pub fn stats(ch: &Changes, a: u64, b: u64) -> Stats {
    let (start, end) = (
        ch.partition_point(|c| c.0 <= a),
        ch.partition_point(|c| c.0 <= b),
    );
    let mut s = Stats {
        changes: end.saturating_sub(start),
        first: start.checked_sub(1).map(|k| ch[k].1.clone()),
        last: end.checked_sub(1).map(|k| ch[k].1.clone()),
        ..Default::default()
    };
    let from = start.saturating_sub(1); // the value in force at `a` comes first
    let one_bit = ch[from..end].iter().all(|c| c.1.len() == 1);
    if ch[from..end].is_empty() {
        return s;
    }
    if one_bit {
        let rises: Vec<u64> = (start.max(1)..end)
            .filter(|&k| ch[k].1 == b"1" && ch[k - 1].1 == b"0")
            .map(|k| ch[k].0)
            .collect();
        s.rising = rises.len();
        if let (Some(f), Some(l), true) = (rises.first(), rises.last(), rises.len() > 1) {
            s.period = Some((l - f) / (rises.len() as u64 - 1));
        }
        if b > a {
            let mut high = 0u64;
            for k in from..end {
                let (t0, t1) = (ch[k].0.max(a), ch.get(k + 1).map_or(b, |n| n.0).min(b));
                if ch[k].1 == b"1" && t1 > t0 {
                    high += t1 - t0;
                }
            }
            s.high = Some(high as f64 / (b - a) as f64);
        }
    } else {
        let nums: Option<Vec<f64>> = ch[from..end].iter().map(|c| as_number(&c.1)).collect();
        s.range = nums.map(|n| {
            n.iter()
                .fold((f64::MAX, f64::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)))
        });
    }
    s
}

/// A CSV field: quoted when it holds a comma, a quote or a line break.
pub fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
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
            unit: String::new(),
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
            unit_exp: None,
            real_count: 0,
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

    fn bare_wave(ts: i8) -> Wave {
        Wave {
            signals: vec![],
            root: Scope::default(),
            start: 0,
            end: 0,
            timescale_exp: ts,
            unit_exp: None,
            real_count: 0,
            path: String::new(),
            file_len: 0,
            loaded_to: 0,
            cache: HashMap::new(),
        }
    }

    #[test]
    fn a_dump_without_design_units_is_detected() {
        let mut w = bare_wave(-9);
        assert!(!w.has_units());
        w.root.children.push(Scope {
            name: "top".into(),
            ..Default::default()
        });
        assert!(
            !w.has_units(),
            "scopes with an empty design unit do not count"
        );
        w.root.children[0].children.push(Scope {
            name: "u".into(),
            unit: "leaf".into(),
            ..Default::default()
        });
        assert!(w.has_units(), "one named unit anywhere is enough");
    }

    #[test]
    fn frequency_of_a_period() {
        assert_eq!(freq_label(10, -9).as_deref(), Some("100MHz")); // 10 ns
        assert_eq!(freq_label(1000, -9).as_deref(), Some("1MHz"));
        assert_eq!(freq_label(4, -12).as_deref(), Some("250GHz")); // 4 ps
        assert_eq!(freq_label(3, -9).as_deref(), Some("333.333MHz"));
        assert_eq!(freq_label(2_000_000, -9).as_deref(), Some("500Hz"));
        assert_eq!(freq_label(0, -9), None);
    }

    #[test]
    fn time_labels_in_any_unit() {
        let mut w = bare_wave(-12); // ps ticks
        assert_eq!(w.time_label(5000), "5000ps");
        w.unit_exp = Some(-9);
        assert_eq!(w.time_label(5000), "5ns");
        assert_eq!(w.time_label(1500), "1.5ns");
        assert_eq!(w.time_label(1), "0.001ns");
        w.unit_exp = Some(-6);
        assert_eq!(w.time_label(2_500_000), "2.5us");
        w.unit_exp = Some(-15);
        assert_eq!(w.time_label(3), "3000fs");
        let ns = bare_wave(-9);
        assert_eq!(ns.time_label(35), "35ns");
        assert_eq!(
            bare_wave(-7).time_label(5),
            "500ns",
            "a 100 ns tick shown in ns"
        );
        assert_eq!(bare_wave(0).display_unit_exp(), 0);
    }

    #[test]
    fn virtual_signals_live_beside_the_real_ones() {
        let mut w = bare_wave(-9);
        let ch: Changes = vec![(0, b"0".to_vec()), (5, b"1".to_vec())];
        let i = w.add_virtual("both", 1, ch.clone());
        assert!(w.is_virtual(i) && w.signals[i].path == "virtual.both");
        assert_eq!(w.changes(i).unwrap(), &ch);
        let j = w.add_virtual("both", 4, vec![(0, b"0000".to_vec())]); // same name: replaced
        assert_eq!(i, j);
        assert_eq!(w.signals[i].width, 4);
        assert_eq!(w.changes(i).unwrap().len(), 1);
        let k = w.add_virtual("other", 1, ch);
        assert_ne!(i, k);
        assert_ne!(w.signals[i].handle, w.signals[k].handle);
        w.remove_virtual(i);
        assert!(w.changes(i).unwrap().is_empty());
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
    #[test]
    fn reads_real_dump() {
        let p = crate::testutil::dump();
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

    /// A dump that is still being written by a running simulation.
    #[test]
    fn refresh_follows_growing_dump() {
        let (_sim, p) = crate::testutil::live_dump(); // killed when this test ends, pass or fail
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

    #[test]
    fn scopes_carry_their_design_unit() {
        let p = crate::testutil::units_dump();
        let w = Wave::open(&p).unwrap();
        assert!(w.has_units());
        let tb = &w.root.children[0];
        assert_eq!((tb.name.as_str(), tb.unit.as_str()), ("tb", "tb"));
        let units: Vec<(&str, &str)> = tb
            .children
            .iter()
            .map(|c| (c.name.as_str(), c.unit.as_str()))
            .collect();
        assert_eq!(units, [("u1", "leaf"), ("u2", "leaf")]);
    }

    #[test]
    fn stats_of_a_clock_and_a_bus() {
        let c = |v: &[(u64, &str)]| -> Changes {
            v.iter().map(|(t, s)| (*t, s.as_bytes().to_vec())).collect()
        };
        // a clock with a 10-tick period, high for half of it
        let clk = c(&[
            (0, "0"),
            (5, "1"),
            (10, "0"),
            (15, "1"),
            (20, "0"),
            (25, "1"),
            (30, "0"),
        ]);
        let s = stats(&clk, 0, 30);
        assert_eq!((s.changes, s.rising, s.period), (6, 3, Some(10)));
        assert_eq!(s.high, Some(0.5));
        // a window that starts mid-way sees the value in force at its start
        let s = stats(&clk, 7, 12);
        assert_eq!((s.changes, s.rising), (1, 0));
        assert_eq!(s.first, Some(b"1".to_vec()));
        assert_eq!(s.high, Some(0.6)); // 1 from 7 to 10, of 7..12
        let bus = c(&[(0, "0011"), (10, "1010"), (20, "0001")]);
        let s = stats(&bus, 0, 30);
        assert_eq!((s.changes, s.range), (2, Some((1.0, 10.0))));
        assert_eq!(s.last, Some(b"0001".to_vec()));
        // an x makes the range unknown; no changes at all is not a panic
        assert_eq!(stats(&c(&[(0, "00"), (5, "x1")]), 0, 9).range, None);
        assert_eq!(stats(&Vec::new(), 0, 9), Stats::default());
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("plain"), "plain");
    }
}
