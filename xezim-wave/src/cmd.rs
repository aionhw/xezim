//! The console's command language: a small subset in the style of common simulator consoles, one command
//! per line, `#` comments. Parsing only; `App::exec` carries the commands out.

#[derive(Debug, PartialEq)]
pub enum Zoom {
    Full,
    In,
    Out,
    Range(String, String),
}

#[derive(Debug, PartialEq)]
pub enum Cmd {
    AddWave {
        pat: String,
        radix: Option<String>, // a radix name, resolved by the window (it knows the definitions)
        color: Option<String>,
        label: Option<String>,
        group: Option<String>,
        format: Option<String>, // analog-step | literal
        height: Option<u32>,
    },
    AddDivider(String),
    WaveHeight {
        pat: String,
        px: u32,
    },
    WaveAnalog {
        pat: String,
        on: bool,
    },
    Search {
        pat: String,
        value: String,
        backward: bool,
    },
    WaveColor {
        pat: String,
        color: String,
    },
    WaveRename {
        pat: String,
        label: String,
    },
    WaveGroup {
        pat: String,
        name: Option<String>,
    }, // None: leave the group
    WaveClear,
    WriteWave(String),
    DeleteWave(String),
    SetRadix {
        pat: String,
        radix: String,
    },
    RadixDefine {
        name: String,
        pairs: Vec<(String, String)>, // value, label
    },
    WaveNames(String),
    CursorAdd(Option<String>),
    CursorDelete(String), // a name, or "all"
    CursorLock {
        name: String,
        on: bool,
    }, // a cursor, or "all"
    CursorSelect(String), // a cursor, or "none"
    Snap(bool),
    Messages(Vec<String>),
    Zoom(Zoom),
    Cursor(String),
    Marker(String),
    Examine(String),
    Run(String), // a time, or "-all"; needs a simulation started with -i
    Now,
    Do(String),
    Echo(String),
    Help,
    Nop,
}

/// Split on whitespace; "double quotes" and {braces} (which nest) group one word.
fn words(line: &str) -> Result<Vec<String>, String> {
    let (mut out, mut cur, mut quote, mut depth, mut inword) =
        (Vec::new(), String::new(), false, 0u32, false);
    for c in line.chars() {
        match c {
            '"' if depth == 0 => {
                quote = !quote;
                inword = true
            }
            '{' if !quote => {
                if depth > 0 {
                    cur.push(c)
                }
                depth += 1;
                inword = true
            }
            '}' if !quote && depth > 0 => {
                depth -= 1;
                if depth > 0 {
                    cur.push(c)
                }
            }
            c if c.is_whitespace() && !quote && depth == 0 => {
                if inword {
                    out.push(std::mem::take(&mut cur));
                    inword = false
                }
            }
            c => {
                cur.push(c);
                inword = true
            }
        }
    }
    if quote || depth > 0 {
        return Err("unterminated quote or brace".into());
    }
    if inword {
        out.push(cur)
    }
    Ok(out)
}

/// Commands that need the simulation stopped: they wait while it runs.
pub fn needs_sim(line: &str) -> bool {
    matches!(parse(line), Ok(Cmd::Run(_) | Cmd::Examine(_) | Cmd::Now))
}

pub fn parse(line: &str) -> Result<Cmd, String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(Cmd::Nop);
    }
    let w = words(line)?;
    let a = |i: usize, what: &str| {
        w.get(i)
            .cloned()
            .ok_or_else(|| format!("{}: missing {what}", w[0]))
    };
    match (w[0].as_str(), w.get(1).map(String::as_str)) {
        ("add", Some("wave")) => {
            let (mut radix_o, mut pat, mut i) = (None, None, 2);
            let (mut color, mut label, mut group) = (None, None, None);
            let (mut format, mut height) = (None, None);
            while i < w.len() {
                match w[i].as_str() {
                    "-radix" => {
                        radix_o = Some(a(i + 1, "radix")?);
                        i += 1
                    }
                    "-color" => {
                        color = Some(a(i + 1, "color")?);
                        i += 1
                    }
                    "-label" | "-name" => {
                        label = Some(a(i + 1, "label")?);
                        i += 1
                    }
                    "-group" => {
                        group = Some(a(i + 1, "group name")?);
                        i += 1
                    }
                    "-divider" => return Ok(Cmd::AddDivider(w[i + 1..].join(" "))),
                    "-format" => {
                        format = Some(a(i + 1, "format")?);
                        i += 1
                    }
                    "-height" => {
                        let h = a(i + 1, "height")?;
                        height = Some(
                            h.parse::<u32>()
                                .map_err(|_| format!("add wave -height: '{h}' is not a number"))?,
                        );
                        i += 1
                    }
                    "-position" | "-max" | "-min" => i += 1, // accepted, ignored: wave.do files carry them
                    "-noupdate" | "-r" | "-recursive" => {}  // `**` already crosses scopes
                    p if p.starts_with('-') => return Err(format!("add wave: unknown option {p}")),
                    p => pat = Some(p.to_string()),
                }
                i += 1;
            }
            Ok(Cmd::AddWave {
                pat: pat.ok_or("add wave: missing signal pattern")?,
                radix: radix_o,
                color,
                label,
                group,
                format,
                height,
            })
        }
        ("delete", Some("wave")) => Ok(Cmd::DeleteWave(a(2, "signal pattern")?)),
        ("radix", Some("define")) => {
            // radix define <name> <value> <label> [<value> <label> ...]
            let name = a(2, "name")?;
            if w.len() < 5 || (w.len() - 3) % 2 != 0 {
                return Err("radix define <name> <value> <label> [<value> <label> ...]".into());
            }
            Ok(Cmd::RadixDefine {
                name,
                pairs: w[3..]
                    .chunks(2)
                    .map(|c| (c[0].clone(), c[1].clone()))
                    .collect(),
            })
        }
        ("radix", _) => {
            // radix <name> <pattern>   (a leading dash, `radix -hex ...`, is also accepted)
            Ok(Cmd::SetRadix {
                pat: a(2, "signal pattern")?,
                radix: a(1, "radix")?.trim_start_matches('-').to_string(),
            })
        }
        ("wave", Some("zoom")) => match w.get(2).map(String::as_str) {
            Some("full") => Ok(Cmd::Zoom(Zoom::Full)),
            Some("in") => Ok(Cmd::Zoom(Zoom::In)),
            Some("out") => Ok(Cmd::Zoom(Zoom::Out)),
            Some("range") => Ok(Cmd::Zoom(Zoom::Range(
                a(3, "start time")?,
                a(4, "end time")?,
            ))),
            _ => Err("wave zoom: full | in | out | range <t0> <t1>".into()),
        },
        ("wave", Some("color")) => Ok(Cmd::WaveColor {
            pat: a(2, "signal pattern")?,
            color: a(3, "color")?,
        }),
        ("wave", Some("rename")) => Ok(Cmd::WaveRename {
            pat: a(2, "signal pattern")?,
            label: a(3, "label")?,
        }),
        ("wave", Some("group")) => Ok(Cmd::WaveGroup {
            pat: a(2, "signal pattern")?,
            name: Some(a(3, "group name")?),
        }),
        ("wave", Some("ungroup")) => Ok(Cmd::WaveGroup {
            pat: a(2, "signal pattern")?,
            name: None,
        }),
        ("wave", Some("divider")) => Ok(Cmd::AddDivider(w[2..].join(" "))),
        ("wave", Some("height")) => {
            let px = a(3, "height in pixels")?;
            Ok(Cmd::WaveHeight {
                pat: a(2, "signal pattern")?,
                px: px
                    .parse()
                    .map_err(|_| format!("wave height: '{px}' is not a number"))?,
            })
        }
        ("wave", Some("analog")) => Ok(Cmd::WaveAnalog {
            pat: a(2, "signal pattern")?,
            on: match a(3, "on or off")?.as_str() {
                "on" => true,
                "off" => false,
                o => return Err(format!("wave analog: expected on or off, not '{o}'")),
            },
        }),
        ("search", _) => {
            let backward = w.iter().any(|x| x == "-prev" || x == "-back");
            let rest: Vec<&String> = w[1..]
                .iter()
                .filter(|x| !matches!(x.as_str(), "-prev" | "-back"))
                .collect();
            match rest.as_slice() {
                [pat, value] => Ok(Cmd::Search {
                    pat: (*pat).clone(),
                    value: (*value).clone(),
                    backward,
                }),
                _ => Err("search [-prev] <signal> <value>".into()),
            }
        }
        ("wave", Some("clear")) => Ok(Cmd::WaveClear),
        ("write", Some("wave")) => Ok(Cmd::WriteWave(a(2, "file")?)),
        ("wave", Some("names")) => Ok(Cmd::WaveNames(a(2, "leaf, full or a number of levels")?)),
        ("wave", Some("snap")) => Ok(Cmd::Snap(match a(2, "on or off")?.as_str() {
            "on" => true,
            "off" => false,
            o => return Err(format!("wave snap: expected on or off, not '{o}'")),
        })),
        ("wave", Some("cursor")) if w.get(2).map(String::as_str) == Some("add") => {
            Ok(Cmd::CursorAdd(w.get(3).cloned()))
        }
        ("wave", Some("cursor")) if w.get(2).map(String::as_str) == Some("delete") => {
            Ok(Cmd::CursorDelete(a(3, "cursor name or all")?))
        }
        ("wave", Some("cursor"))
            if matches!(w.get(2).map(String::as_str), Some("lock" | "unlock")) =>
        {
            Ok(Cmd::CursorLock {
                name: a(3, "cursor name or all")?,
                on: w[2] == "lock",
            })
        }
        ("wave", Some("cursor")) if w.get(2).map(String::as_str) == Some("select") => {
            Ok(Cmd::CursorSelect(a(3, "cursor name or none")?))
        }
        ("messages", _) => Ok(Cmd::Messages(w[1..].to_vec())),
        ("wave", Some("cursor")) => Ok(Cmd::Cursor(a(2, "time")?)),
        ("wave", Some("marker")) => Ok(Cmd::Marker(a(2, "time")?)),
        ("run", _) => Ok(Cmd::Run(a(1, "time or -all")?)),
        ("now", _) => Ok(Cmd::Now),
        ("examine", _) => Ok(Cmd::Examine(a(1, "signal pattern")?)),
        ("do" | "source", _) => Ok(Cmd::Do(a(1, "file")?)),
        ("echo", _) => Ok(Cmd::Echo(w[1..].join(" "))),
        ("help" | "?", _) => Ok(Cmd::Help),
        _ => Err(format!("unknown command '{}' (try help)", w[0])),
    }
}

pub const HELP: &str = "\
add wave [-radix <name>] [-color red|#rrggbb] [-label <name>] [-group <name>] <pattern>
                                          add signals (e.g. /t/*, t.u1.**, clk)
add wave -divider <text>                  a divider row (also: wave divider <text>)
wave color <pattern> <color>              wave rename <pattern> <label>
wave group <pattern> <name>               wave ungroup <pattern>      wave clear
wave height <pattern> <pixels>            wave analog <pattern> on|off   (a bus as a stepped line)
search [-prev] <signal> <value>           move the cursor to the next/previous time the signal
                                          equals the value (0x40, b0101, d64; the signal's radix
                                          with no prefix). `n` / Shift+N repeat it
write wave <file>                         save the window as a script `do` reads back
delete wave <pattern>                     remove signals from the view
radix <name> <pattern>                    hex bin dec signed octal ascii, or a defined one
radix define <name> <value> <label> ...   show values as names (an enum); values: 3, 0x3, b11
wave names leaf|full|<n>                  the name column: leaf, full path, or the last n scopes
wave cursor add [time]   wave cursor delete <name>|all   wave snap on|off
wave cursor lock|unlock <name>|all        wave cursor select <name>|none   (names: 1, 2, marker)
messages [show|hide|clear|list|unit <ns|ps|..>]   log messages on the timeline (m / Shift+M: next / prev)
wave zoom full | in | out | range <t0> <t1>
wave cursor <time>      wave marker <time>      (time: 50ns, 1.5us; ns when no unit)
examine <pattern>                         value at the cursor (end of dump without one);
                                          the live value while a simulation is paused (-i)
run <time>|-all                           advance the simulation (xezim-wave -i only)
now                                       simulation time (-i only)
do <file>                                 run a script (# comments)
echo <text>   help
Patterns: '/' or '.' separate scopes; * matches within a scope, ** across scopes;
a bare name matches that signal in any scope.";

/// Glob over dotted signal paths. `/` is a separator like `.`.
pub fn matches(pat: &str, path: &str) -> bool {
    let pat = pat.replace('/', ".");
    let pat = pat.trim_start_matches('.');
    if !pat.contains('.') && !pat.contains('*') {
        return path.rsplit('.').next() == Some(pat); // bare name: any scope
    }
    let (p, t): (Vec<char>, Vec<char>) = (pat.chars().collect(), path.chars().collect());
    glob(&p, &t)
}

fn glob(p: &[char], t: &[char]) -> bool {
    match p.split_first() {
        None => t.is_empty(),
        Some(('*', rest)) => {
            if let Some((&'*', rest2)) = rest.split_first() {
                // `**`: any characters
                return (0..=t.len()).any(|k| glob(rest2, &t[k..]));
            }
            // `*`: any characters except the scope separator
            (0..=t.len())
                .take_while(|&k| k == 0 || t[k - 1] != '.')
                .any(|k| glob(rest, &t[k..]))
        }
        Some(('?', rest)) => t.first().is_some_and(|&c| c != '.') && glob(rest, &t[1..]),
        Some((c, rest)) => t.first() == Some(c) && glob(rest, &t[1..]),
    }
}

/// `<number>[fs|ps|ns|us|ms|s]` (ns when no unit) in dump ticks of 10^`ts_exp` seconds.
pub fn parse_time(s: &str, ts_exp: i8) -> Result<u64, String> {
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let n: f64 = s[..end].parse().map_err(|_| format!("bad time '{s}'"))?;
    let unit = match s[end..].trim() {
        "" | "ns" => -9,
        "fs" => -15,
        "ps" => -12,
        "us" => -6,
        "ms" => -3,
        "s" => 0,
        u => return Err(format!("unknown time unit '{u}'")),
    };
    Ok((n * 10f64.powi(unit - ts_exp as i32)).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        assert_eq!(
            parse("add wave -radix bin /t/cnt"),
            Ok(Cmd::AddWave {
                pat: "/t/cnt".into(),
                radix: Some("bin".into()),
                color: None,
                label: None,
                group: None,
                format: None,
                height: None
            })
        );
        assert_eq!(parse("  # comment"), Ok(Cmd::Nop));
        assert_eq!(
            parse("radix -hex t.*"),
            Ok(Cmd::SetRadix {
                pat: "t.*".into(),
                radix: "hex".into()
            })
        );
        assert_eq!(
            parse("wave zoom range 10ns 50ns"),
            Ok(Cmd::Zoom(Zoom::Range("10ns".into(), "50ns".into())))
        );
        assert_eq!(
            parse("echo {hello world}"),
            Ok(Cmd::Echo("hello world".into()))
        );
        assert_eq!(parse("echo {a {b c}} d"), Ok(Cmd::Echo("a {b c} d".into())));
        assert!(needs_sim("run 5ns") && needs_sim("now") && !needs_sim("add wave x"));
        assert_eq!(parse("run 100ns"), Ok(Cmd::Run("100ns".into())));
        assert_eq!(parse("run -all"), Ok(Cmd::Run("-all".into())));
        assert!(parse("run").is_err());
        assert_eq!(
            parse("search -prev cnt 0x40"),
            Ok(Cmd::Search {
                pat: "cnt".into(),
                value: "0x40".into(),
                backward: true
            })
        );
        assert!(parse("search cnt").is_err());
        assert_eq!(
            parse("wave analog cnt on"),
            Ok(Cmd::WaveAnalog {
                pat: "cnt".into(),
                on: true
            })
        );
        assert!(parse("wave analog cnt maybe").is_err());
        assert_eq!(
            parse("wave height cnt 72"),
            Ok(Cmd::WaveHeight {
                pat: "cnt".into(),
                px: 72
            })
        );
        assert!(parse("add wave -height tall cnt").is_err());
        assert_eq!(
            parse("radix define states 0 IDLE 1 {RUN NOW}"),
            Ok(Cmd::RadixDefine {
                name: "states".into(),
                pairs: vec![("0".into(), "IDLE".into()), ("1".into(), "RUN NOW".into())]
            })
        );
        assert!(parse("radix define states 0").is_err());
        assert_eq!(parse("wave names 2"), Ok(Cmd::WaveNames("2".into())));
        assert_eq!(parse("wave snap off"), Ok(Cmd::Snap(false)));
        assert_eq!(
            parse("wave cursor add 35ns"),
            Ok(Cmd::CursorAdd(Some("35ns".into())))
        );
        assert_eq!(parse("wave cursor add"), Ok(Cmd::CursorAdd(None)));
        assert_eq!(
            parse("wave cursor delete C1"),
            Ok(Cmd::CursorDelete("C1".into()))
        );
        assert_eq!(parse("wave cursor 35ns"), Ok(Cmd::Cursor("35ns".into())));
        assert_eq!(
            parse("wave cursor lock {Cursor 2}"),
            Ok(Cmd::CursorLock {
                name: "Cursor 2".into(),
                on: true
            })
        );
        assert_eq!(
            parse("wave cursor unlock all"),
            Ok(Cmd::CursorLock {
                name: "all".into(),
                on: false
            })
        );
        assert_eq!(
            parse("wave cursor select none"),
            Ok(Cmd::CursorSelect("none".into()))
        );
        assert!(parse("wave cursor lock").is_err());
        assert_eq!(
            parse("messages unit ns"),
            Ok(Cmd::Messages(vec!["unit".into(), "ns".into()]))
        );
        assert!(parse("add wave").is_err());
        assert!(parse("add wave -bogus x").is_err());
        assert!(parse("frobnicate").is_err());
        assert!(parse("echo \"open").is_err());
    }

    #[test]
    fn globs() {
        assert!(matches("/t/*", "t.clk"));
        assert!(!matches("/t/*", "t.u1.clk")); // * stays in one scope
        assert!(matches("t.**", "t.u1.clk"));
        assert!(matches("t.u?.clk", "t.u1.clk"));
        assert!(matches("clk", "t.u1.clk")); // bare name: any scope
        assert!(!matches("clk", "t.u1.clk2"));
        assert!(!matches("t.cnt", "t.clk"));
    }

    #[test]
    fn times() {
        assert_eq!(parse_time("50ns", -9), Ok(50));
        assert_eq!(parse_time("50", -9), Ok(50));
        assert_eq!(parse_time("1.5us", -9), Ok(1500));
        assert_eq!(parse_time("2ns", -12), Ok(2000)); // dump in ps
        assert!(parse_time("5xs", -9).is_err());
    }
}
