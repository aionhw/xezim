//! Messages in the simulation's log, for markers on the timeline. Two formats:
//!   xezim:  `** Error: text`   then   `   Time: 5000  Scope: t.as1`   (time in dump ticks)
//!   UVM:    `UVM_ERROR file.sv(49) @ 1305: scope [ID] text`   (time in the design's unit)
//! No GUI code here, so it can be tested.

#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub enum Sev {
    Info,
    Warning,
    Error,
    Fatal,
}

impl Sev {
    pub fn word(&self) -> &'static str {
        match self {
            Sev::Info => "INFO",
            Sev::Warning => "WARNING",
            Sev::Error => "ERROR",
            Sev::Fatal => "FATAL",
        }
    }
}

/// A message as read from the log. `uvm` times are in the design's own unit, which the
/// window converts to ticks; the others are already ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct Raw {
    pub t: u64,
    pub uvm: bool,
    pub sev: Sev,
    pub scope: String,
    pub text: String,
    pub loc: String, // `file:line` of the code that printed it, when the log says (UVM)
}

/// A message with its time in dump ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub t: u64,
    pub sev: Sev,
    pub scope: String,
    pub text: String,
    pub loc: String,
}

/// Remove ANSI colour codes (`ESC [ ... m`), which a runner may add.
pub fn strip_ansi(s: &str) -> String {
    let (mut out, mut it) = (String::new(), s.chars().peekable());
    while let Some(c) = it.next() {
        if c == '\x1b' && it.peek() == Some(&'[') {
            for d in it.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[derive(Default)]
pub struct Parser {
    pending: Option<(Sev, String)>, // an xezim `** Error:` line waiting for its `Time:` line
}

impl Parser {
    pub fn feed(&mut self, line: &str) -> Option<Raw> {
        let line = strip_ansi(line);
        let line = line.trim_end();
        if let Some((sev, text)) = self.pending.take() {
            if let Some(rest) = line.trim_start().strip_prefix("Time:") {
                let mut w = rest.split_whitespace();
                let t = w.next()?.parse().ok()?;
                let scope = if w.next() == Some("Scope:") {
                    w.next().unwrap_or("").to_string()
                } else {
                    String::new()
                };
                return Some(Raw {
                    t,
                    uvm: false,
                    sev,
                    scope,
                    text,
                    loc: String::new(),
                });
            }
            // Not the expected second line: fall through and read this line on its own.
        }
        if let Some(rest) = line.strip_prefix("** ") {
            let (sev, text) = [
                ("Error: ", Sev::Error),
                ("Warning: ", Sev::Warning),
                ("Fatal: ", Sev::Fatal),
                ("Note: ", Sev::Info),
            ]
            .iter()
            .find_map(|(p, s)| rest.strip_prefix(p).map(|t| (*s, t.to_string())))?;
            self.pending = Some((sev, text));
            return None;
        }
        let (sev, rest) = [
            ("UVM_INFO", Sev::Info),
            ("UVM_WARNING", Sev::Warning),
            ("UVM_ERROR", Sev::Error),
            ("UVM_FATAL", Sev::Fatal),
        ]
        .iter()
        .find_map(|(p, s)| line.strip_prefix(p).map(|r| (*s, r)))?;
        let at = rest.find(" @ ")?;
        let after = &rest[at + 3..];
        let digits = after.find(':')?;
        let t: u64 = after[..digits].trim().parse().ok()?;
        let body = after[digits + 1..].trim();
        let (scope, text) = body.split_once(' ').unwrap_or((body, ""));
        // `UVM_ERROR file.sv(49) @ 1305:` the part before ` @ ` is the file and line
        let loc = rest[..at]
            .trim()
            .strip_suffix(')')
            .and_then(|s| s.rsplit_once('('))
            .map_or(String::new(), |(f, l)| format!("{f}:{l}"));
        Some(Raw {
            t,
            uvm: true,
            sev,
            scope: scope.to_string(),
            text: text.trim().to_string(),
            loc,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xezim_messages_take_two_lines() {
        let mut p = Parser::default();
        assert_eq!(p.feed("** Error: a was low"), None);
        let m = p.feed("   Time: 5000  Scope: t.as1").unwrap();
        assert_eq!((m.t, m.sev, m.uvm), (5000, Sev::Error, false));
        assert_eq!((m.scope.as_str(), m.text.as_str()), ("t.as1", "a was low"));
        assert_eq!(p.feed("** Warning: careful"), None);
        assert_eq!(p.feed("   Time: 12  Scope: t").unwrap().sev, Sev::Warning);
    }

    #[test]
    fn a_uvm_message_keeps_its_file_and_line() {
        let mut p = Parser::default();
        let m = p
            .feed("UVM_ERROR /tb/pkg.sv(112) @ 5: top [SB] bad")
            .unwrap();
        assert_eq!(m.loc, "/tb/pkg.sv:112");
        assert_eq!(
            p.feed("UVM_INFO @ 0: top [X] no file").map(|m| m.loc),
            Some(String::new())
        );
    }

    #[test]
    fn a_broken_pair_does_not_stick() {
        let mut p = Parser::default();
        assert_eq!(p.feed("** Error: x"), None);
        assert_eq!(p.feed("some other line"), None); // dropped, not glued to the next message
        assert_eq!(p.feed("   Time: 5  Scope: t"), None);
    }

    #[test]
    fn uvm_messages_one_line_with_or_without_colour() {
        let mut p = Parser::default();
        let m = p.feed("UVM_ERROR /home/u/tb/adder_pkg.sv(112) @ 1305: uvm_test_top.env.sb [SB] sum mismatch 5 != 6").unwrap();
        assert_eq!((m.t, m.sev, m.uvm), (1305, Sev::Error, true));
        assert_eq!(m.scope, "uvm_test_top.env.sb");
        assert_eq!(m.text, "[SB] sum mismatch 5 != 6");
        let c = p
            .feed("\x1b[31mUVM_WARNING a.sv(1) @ 20: reporter [COVER] zero: not hit\x1b[0m")
            .unwrap();
        assert_eq!((c.t, c.sev), (20, Sev::Warning));
        assert_eq!(
            p.feed("UVM_INFO @ 0: reporter [RNTST] Running test")
                .unwrap()
                .sev,
            Sev::Info
        );
    }

    #[test]
    fn other_lines_are_ignored() {
        let mut p = Parser::default();
        for l in [
            "Simulation finished at time 50 ($finish called)",
            "--- UVM Report Summary ---",
            "UVM_ERROR :    0",
            "** Something: odd",
            "",
        ] {
            assert_eq!(p.feed(l), None, "{l}");
        }
    }

    #[test]
    fn severities_order() {
        assert!(Sev::Fatal > Sev::Error && Sev::Error > Sev::Warning && Sev::Warning > Sev::Info);
    }
}
