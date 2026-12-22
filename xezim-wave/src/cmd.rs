//! The console's command language: a small subset in the style of common simulator consoles, one command
//! per line, `#` comments. Parsing only; `App::exec` carries the commands out.

#[derive(Debug, PartialEq)]
pub enum Zoom {
    Full,
    In,
    Out,
    Range(String, String),
    Cursors, // the span between the outermost cursors
    Last,    // back to the previous zoom
    Next,    // and forward again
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
        recursive: bool, // -r: a scope's signals and everything below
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
    Restart,
    Open(String),
    Coverage(Vec<String>), // show | hide | reload | open <file>
    Stats(Option<String>),
    Export(String, Option<String>),
    WaveAxis(bool), // true: times relative to Cursor 1
    Screenshot(String),
    Bookmark(Vec<String>), // add <name> | goto <name> | delete <name> | list
    Set(String, String),   // ("", "") lists the variables
    Alias(String, String), // ("", "") lists the aliases
    WaveTimeUnit(String),
    WaveGrid(String),
    WaveScale(String),
    WaveVirtual {
        name: String,
        expr: String,
        show: bool, // also add a row for it (`defvirtual` only defines it)
    },
    WaveUnvirtual(String),
    WaveExpand(String),
    WaveRange {
        pat: String,
        min: Option<f64>,
        max: Option<f64>,
    }, // None: automatic
    WaveFormat {
        pat: String,
        format: String,
    },
    WaveCounts(bool),
    WaveTreeValues(bool),
    WaveDelta(bool), // false: the difference between cursors as a time, true: as a frequency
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
            let (mut format, mut height, mut recursive) = (None, None, false);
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
                    "-r" | "-recursive" => recursive = true,
                    "-noupdate" => {}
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
                recursive,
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
            Some("cursors") => Ok(Cmd::Zoom(Zoom::Cursors)),
            Some("in") => Ok(Cmd::Zoom(Zoom::In)),
            Some("out") => Ok(Cmd::Zoom(Zoom::Out)),
            Some("last") => Ok(Cmd::Zoom(Zoom::Last)),
            Some("next") => Ok(Cmd::Zoom(Zoom::Next)),
            Some("range") => Ok(Cmd::Zoom(Zoom::Range(
                a(3, "start time")?,
                a(4, "end time")?,
            ))),
            _ => Err("wave zoom: full | in | out | last | next | range <t0> <t1>".into()),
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
                _ => Err("search [-prev] <signal> <value|rising|falling|change>".into()),
            }
        }
        ("wave", Some("bookmark")) => Ok(Cmd::Bookmark(w[2..].to_vec())),
        ("wave", Some("timeunit")) => Ok(Cmd::WaveTimeUnit(a(2, "ps, ns, us, ms, s or auto")?)),
        ("wave", Some("grid")) => Ok(Cmd::WaveGrid(a(2, "a time or auto")?)),
        ("wave", Some("scale")) => Ok(Cmd::WaveScale(a(2, "a factor such as 1.25")?)),
        ("wave", Some(kind @ ("virtual" | "defvirtual"))) => {
            if w.len() < 4 {
                return Err(
                    "wave virtual <name> <expression>   e.g. wave virtual diff {sum - a}".into(),
                );
            }
            Ok(Cmd::WaveVirtual {
                name: w[2].clone(),
                expr: w[3..].join(" "),
                show: kind == "virtual",
            })
        }
        ("wave", Some("unvirtual")) => Ok(Cmd::WaveUnvirtual(a(2, "name")?)),
        ("wave", Some("expand")) => Ok(Cmd::WaveExpand(a(2, "signal pattern")?)),
        ("wave", Some("range")) => {
            let num = |i: usize, what: &str| -> Result<Option<f64>, String> {
                let v = a(i, what)?;
                if v == "auto" {
                    Ok(None)
                } else {
                    v.parse()
                        .map(Some)
                        .map_err(|_| format!("wave range: '{v}' is not a number"))
                }
            };
            Ok(Cmd::WaveRange {
                pat: a(2, "signal pattern")?,
                min: if w.get(3).map(String::as_str) == Some("auto") {
                    None
                } else {
                    num(3, "min or auto")?
                },
                max: if w.get(3).map(String::as_str) == Some("auto") {
                    None
                } else {
                    num(4, "max")?
                },
            })
        }
        ("wave", Some("format")) => Ok(Cmd::WaveFormat {
            pat: a(2, "signal pattern")?,
            format: a(3, "literal, analog-step or event")?,
        }),
        ("wave", Some("delta")) => Ok(Cmd::WaveDelta(match a(2, "time or freq")?.as_str() {
            "time" => false,
            "freq" | "frequency" => true,
            o => return Err(format!("wave delta: expected time or freq, not '{o}'")),
        })),
        ("wave", Some("treevalues")) => {
            Ok(Cmd::WaveTreeValues(match a(2, "on or off")?.as_str() {
                "on" => true,
                "off" => false,
                o => return Err(format!("wave treevalues: expected on or off, not '{o}'")),
            }))
        }
        ("wave", Some("counts")) => Ok(Cmd::WaveCounts(match a(2, "on or off")?.as_str() {
            "on" => true,
            "off" => false,
            o => return Err(format!("wave counts: expected on or off, not '{o}'")),
        })),
        ("set", _) => Ok(match w.len() {
            1 => Cmd::Set(String::new(), String::new()),
            2 => return Err("set <name> <value>".into()),
            _ => Cmd::Set(w[1].clone(), w[2..].join(" ")),
        }),
        ("alias", _) => Ok(match w.len() {
            1 => Cmd::Alias(String::new(), String::new()),
            2 => return Err("alias <name> <command...>".into()),
            _ => Cmd::Alias(w[1].clone(), w[2..].join(" ")),
        }),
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
        ("restart", _) => Ok(Cmd::Restart),
        ("open", _) => Ok(Cmd::Open(a(1, "a .fst file")?)),
        ("coverage", _) => Ok(Cmd::Coverage(w[1..].to_vec())),
        ("wave", Some("axis")) => Ok(Cmd::WaveAxis(
            match a(2, "relative or absolute")?.as_str() {
                "relative" | "rel" => true,
                "absolute" | "abs" => false,
                o => {
                    return Err(format!(
                        "wave axis: expected relative or absolute, not '{o}'"
                    ));
                }
            },
        )),
        ("wave", Some("stats")) => Ok(Cmd::Stats(w.get(2).cloned())),
        ("wave", Some("export")) => Ok(Cmd::Export(a(2, "file")?, w.get(3).cloned())),
        ("wave", Some("screenshot")) => Ok(Cmd::Screenshot(
            w.get(2).cloned().unwrap_or_else(|| "xezim-wave.png".into()),
        )),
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
                                          with no prefix). `n` / Shift+N repeat it. A word instead
                                          of a value: rising, falling, change or x (a value with an unknown bit)
                                          (Ctrl+F: this prompt)
restart                                   start the simulation again and keep the window
                                          (only for a design run by xezim-wave)
wave screenshot [file.png]                save the window as a PNG
wave stats [pattern]                      edges, period, duty and range between the cursors (selected rows, or the pattern)
wave export <file.csv> [pattern]          the values between the cursors as CSV, one row per change
add wave <signal>[7:4]                    a bit slice as its own row (also [3])
add wave -r <scope>                       the scope's signals and everything below it
coverage [show|hide|reload|open <file>]      the Coverage window: assertions, covergroups, code coverage
                                          from xezim_cov.json (found by itself after a run); key v:
                                          next assertion failure on the timeline (Shift+V: previous)
open <file.fst>                           show another dump (also: drop a file on the window)
write wave <file>                         save the window as a script `do` reads back
delete wave <pattern>                     remove signals from the view
radix <name> <pattern>                    hex bin dec signed octal ascii, or a defined one
radix define <name> <value> <label> ...   show values as names (an enum); values: 3, 0x3, b11
wave zoom last|next                       back and forward through earlier zooms (Alt+Left / Alt+Right)
wave bookmark add|goto|delete|list [<name>]   remember a zoom range and the cursors
wave timeunit ps|ns|us|ms|s|auto          the unit times are shown in
wave grid <time>|auto                     ruler grid spacing           wave scale <factor>: text size
wave virtual <name> <expr>                a computed wave: {sum - a}, {cnt > 5}, {a & b}, {cnt[3:0]}
wave unvirtual <name>                     wave expand <bus>: a row per bit
wave range <pattern> <min> <max>|auto     the analog scale             wave counts on|off: transitions in view
wave treevalues on|off                    values at the cursor in the signal tree
wave delta time|freq                      the Difference row between cursors (click it to switch)
wave format <pattern> literal|analog-step|event
set <name> <value>   alias <name> <command...>   $name in later lines; {braces} keep text as is
wave names leaf|full|<n>                  the name column: leaf, full path, or the last n scopes
wave cursor add [time]   wave cursor delete <name>|all   wave snap on|off
wave cursor lock|unlock <name>|all        wave cursor select <name>|none   (names: 1, 2, marker)
messages [show|hide|clear|list|unit <ns|ps|..>]   log messages on the timeline (m / Shift+M: next / prev)
wave zoom full | in | out | cursors | range <t0> <t1>   (cursors, key c: between the outer cursors)
wave axis relative|absolute               the ruler in time from Cursor 1, or absolute
wave cursor <time>      wave marker <time>      (time: 50ns, 1.5us; ns when no unit)
examine <pattern>                         value at the cursor (end of dump without one);
                                          the live value while a simulation is paused (-i)
run <time>|-all                           advance the simulation (xezim-wave -i only)
now                                       simulation time (-i only)
do <file>                                 run a script (# comments)
echo <text>   help
Patterns: '/' or '.' separate scopes; * matches within a scope, ** across scopes;
a bare name matches that signal in any scope.";

/// Case-insensitive wildcard match for a filter box: `*` is any text, `?` one character.
/// With no wildcard the pattern is a substring test.
pub fn wild(pat: &str, text: &str) -> bool {
    if !pat.contains(['*', '?']) {
        // No allocation: a filter box runs this over every line of a long log, every frame.
        // (shortcut: only ASCII letters fold case; accented capitals do not.)
        let p = pat.as_bytes();
        return p.is_empty()
            || text
                .as_bytes()
                .windows(p.len())
                .any(|w| w.eq_ignore_ascii_case(p));
    }
    let (p, t) = (pat.to_lowercase(), text.to_lowercase());
    fn go(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|k| go(rest, &t[k..])),
            Some(('?', rest)) => !t.is_empty() && go(rest, &t[1..]),
            Some((c, rest)) => t.first() == Some(c) && go(rest, &t[1..]),
        }
    }
    go(
        &p.chars().collect::<Vec<_>>(),
        &t.chars().collect::<Vec<_>>(),
    )
}

/// The result of asking for completion at the end of `input`.
#[derive(Debug, PartialEq)]
pub struct Completion {
    pub input: String,        // the line after completing as far as is certain
    pub options: Vec<String>, // all the candidates, when there is more than one
}

const COMMANDS: &[&str] = &[
    "add", "alias", "coverage", "delete", "do", "echo", "examine", "help", "messages", "now",
    "open", "radix", "restart", "run", "search", "set", "source", "wave", "write",
];
const WAVE_SUBS: &[&str] = &[
    "analog",
    "axis",
    "bookmark",
    "clear",
    "color",
    "counts",
    "cursor",
    "defvirtual",
    "delta",
    "divider",
    "expand",
    "export",
    "format",
    "grid",
    "group",
    "height",
    "marker",
    "names",
    "range",
    "rename",
    "scale",
    "screenshot",
    "snap",
    "stats",
    "timeunit",
    "treevalues",
    "ungroup",
    "unvirtual",
    "virtual",
    "zoom",
];

/// Complete the last word of `input`: a command, a `wave` subcommand, or a signal path
/// (shown as `/top/sub/sig`). `paths` are the dotted signal paths.
pub fn complete(input: &str, paths: &[String]) -> Completion {
    let cut = input.rfind(char::is_whitespace).map_or(0, |i| i + 1);
    let (head, tok) = input.split_at(cut);
    let words: Vec<&str> = head.split_whitespace().collect();
    let words_before = words.len();
    let (cands, space): (Vec<String>, bool) = match (words_before, words.first().copied()) {
        (0, _) => (COMMANDS.iter().map(|s| s.to_string()).collect(), true),
        (1, Some("wave")) => (WAVE_SUBS.iter().map(|s| s.to_string()).collect(), true),
        (1, Some("add" | "delete" | "write")) => (vec!["wave".to_string()], true),
        (1, Some("radix")) => (
            ["define", "hex", "bin", "dec", "signed", "octal", "ascii"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            true,
        ),
        _ => {
            let tn = tok.trim_start_matches('/').replace('.', "/");
            let mut v: Vec<String> = paths
                .iter()
                .map(|p| format!("/{}", p.replace('.', "/")))
                .filter(|sp| {
                    let body = sp.trim_start_matches('/');
                    body.starts_with(&tn)
                        || (!tn.contains('/')
                            && body.rsplit('/').next().is_some_and(|l| l.starts_with(&tn)))
                })
                .collect();
            v.sort();
            v.dedup();
            (v, false)
        }
    };
    // Commands match the typed prefix literally; paths were matched above.
    let mut options: Vec<String> = if space {
        cands.into_iter().filter(|c| c.starts_with(tok)).collect()
    } else {
        cands
    };
    options.sort();
    options.dedup();
    match options.len() {
        0 => Completion {
            input: input.to_string(),
            options,
        },
        1 => Completion {
            input: format!("{head}{}{}", options[0], if space { " " } else { "" }),
            options: vec![],
        },
        _ => {
            // As much as all candidates share.
            let first = &options[0];
            let mut n = first.len();
            for o in &options[1..] {
                n = n.min(
                    first
                        .chars()
                        .zip(o.chars())
                        .take_while(|(a, b)| a == b)
                        .count(),
                );
            }
            let common: String = first.chars().take(n).collect();
            // For a path typed without its leading '/', keep what the user wrote if the
            // shared part is not longer.
            let new_tok = if common.len() > tok.len() || tok.starts_with('/') || words_before < 2 {
                common
            } else {
                tok.to_string()
            };
            Completion {
                input: format!("{head}{new_tok}"),
                options,
            }
        }
    }
}

/// Apply aliases and `$variables` to a console line. An alias replaces the first word
/// (once); `$name` and `${name}` become the variable's value, except inside {braces}.
pub fn expand(
    line: &str,
    vars: &std::collections::HashMap<String, String>,
    aliases: &std::collections::HashMap<String, String>,
) -> Result<String, String> {
    let line = line.trim_start();
    let first_end = line.find(char::is_whitespace).unwrap_or(line.len());
    let (first, rest) = line.split_at(first_end);
    let skip = matches!(first, "alias" | "set");
    let mut out = match aliases.get(first) {
        Some(a) if !skip => format!("{a}{rest}"),
        _ => line.to_string(),
    };
    if skip && first != "set" {
        return Ok(out);
    }
    if !out.contains('$') {
        return Ok(out);
    }
    let (mut res, mut depth, chars) = (String::new(), 0usize, out.chars().collect::<Vec<_>>());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' => {
                depth += 1;
                res.push('{');
            }
            '}' => {
                depth = depth.saturating_sub(1);
                res.push('}');
            }
            '$' if depth == 0 => {
                let braced = chars.get(i + 1) == Some(&'{');
                let start = i + 1 + usize::from(braced);
                let mut j = start;
                while j < chars.len()
                    && (chars[j].is_alphanumeric() || chars[j] == '_')
                    && !(braced && chars[j] == '}')
                {
                    j += 1;
                }
                let name: String = chars[start..j].iter().collect();
                if name.is_empty() {
                    res.push('$');
                } else {
                    res.push_str(vars.get(&name).ok_or(format!("unknown variable ${name}"))?);
                    i = if braced && chars.get(j) == Some(&'}') {
                        j
                    } else {
                        j - 1
                    };
                }
            }
            c => res.push(c),
        }
        i += 1;
    }
    out = res;
    Ok(out)
}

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
                height: None,
                recursive: false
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
        assert_eq!(parse("wave zoom last"), Ok(Cmd::Zoom(Zoom::Last)));
        assert_eq!(
            parse("wave bookmark add start"),
            Ok(Cmd::Bookmark(vec!["add".into(), "start".into()]))
        );
        assert_eq!(
            parse("wave virtual diff {sum - a}"),
            Ok(Cmd::WaveVirtual {
                name: "diff".into(),
                expr: "sum - a".into(),
                show: true
            })
        );
        assert_eq!(
            parse("wave virtual both {{a, b}}"),
            Ok(Cmd::WaveVirtual {
                name: "both".into(),
                expr: "{a, b}".into(),
                show: true
            })
        );
        assert_eq!(
            parse("wave defvirtual d {a + b}"),
            Ok(Cmd::WaveVirtual {
                name: "d".into(),
                expr: "a + b".into(),
                show: false
            })
        );
        assert!(parse("wave virtual onlyname").is_err());
        assert_eq!(
            parse("wave range cnt 0 255"),
            Ok(Cmd::WaveRange {
                pat: "cnt".into(),
                min: Some(0.0),
                max: Some(255.0)
            })
        );
        assert_eq!(
            parse("wave range cnt auto"),
            Ok(Cmd::WaveRange {
                pat: "cnt".into(),
                min: None,
                max: None
            })
        );
        assert!(parse("wave range cnt 0 big").is_err());
        assert_eq!(
            parse("wave format cnt event"),
            Ok(Cmd::WaveFormat {
                pat: "cnt".into(),
                format: "event".into()
            })
        );
        assert_eq!(parse("wave counts on"), Ok(Cmd::WaveCounts(true)));
        assert_eq!(
            parse("set clk_path /t/clk"),
            Ok(Cmd::Set("clk_path".into(), "/t/clk".into()))
        );
        assert_eq!(parse("set"), Ok(Cmd::Set(String::new(), String::new())));
        assert!(parse("set onlyname").is_err());
        assert_eq!(
            parse("alias aw add wave -color red"),
            Ok(Cmd::Alias("aw".into(), "add wave -color red".into()))
        );
        assert!(parse("add wave").is_err());
        assert!(parse("add wave -bogus x").is_err());
        assert!(parse("frobnicate").is_err());
        assert!(parse("echo \"open").is_err());
    }

    #[test]
    fn filter_wildcards() {
        assert!(wild("cnt", "my_cnt_reg"), "no wildcard: substring");
        assert!(wild("CNT", "my_cnt_reg"), "case-insensitive");
        assert!(!wild("abcd", "ab"), "a pattern longer than the text");
        assert!(wild("é", "café"), "a multibyte letter is matched as bytes");
        assert!(wild("", "x"), "the empty pattern matches");
        assert!(wild("my*reg", "my_cnt_reg"));
        assert!(wild("c?t", "cnt"));
        assert!(!wild("c?t", "count"));
        assert!(
            !wild("a*b", "cab_x"),
            "a wildcard pattern matches the whole name"
        );
        assert!(wild("*cnt*", "my_cnt_reg"));
    }

    fn paths() -> Vec<String> {
        ["t.clk", "t.cnt", "t.u1.cnt", "t.u1.cnt2"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    /// Everything completion offers is a command the parser knows (it once offered
    /// `restart`, `step` and others that do not exist).
    #[test]
    fn completion_offers_only_real_commands() {
        let unknown = |line: &str| {
            parse(line)
                .err()
                .is_some_and(|e| e.starts_with("unknown command"))
        };
        for c in COMMANDS {
            // some commands only exist with a second word
            let line = match *c {
                "add" | "delete" | "write" => format!("{c} wave x"),
                "radix" => "radix hex x".to_string(),
                "wave" => "wave clear".to_string(),
                c => c.to_string(),
            };
            assert!(
                !unknown(&line),
                "completion offers '{c}', which the parser does not know"
            );
        }
        for sub in WAVE_SUBS {
            assert!(
                !unknown(&format!("wave {sub}")),
                "completion offers 'wave {sub}', which the parser does not know"
            );
        }
        assert!(
            COMMANDS.windows(2).all(|w| w[0] < w[1]),
            "kept sorted, without repeats"
        );
        assert!(WAVE_SUBS.windows(2).all(|w| w[0] < w[1]));
        // and what the parser knows for `wave` is offered
        for sub in [
            "virtual",
            "defvirtual",
            "delta",
            "treevalues",
            "bookmark",
            "zoom",
            "cursor",
        ] {
            assert!(WAVE_SUBS.contains(&sub), "completion lacks 'wave {sub}'");
        }
    }

    #[test]
    fn completion() {
        let c = complete("wa", &paths());
        assert_eq!(
            c,
            Completion {
                input: "wave ".into(),
                options: vec![]
            }
        );
        let c = complete("wave zo", &paths());
        assert_eq!(c.input, "wave zoom ");
        let c = complete("add wave /t/cl", &paths());
        assert_eq!(c.input, "add wave /t/clk");
        let c = complete("add wave /t/c", &paths());
        assert_eq!(
            c.input, "add wave /t/c",
            "clk and cnt share only what is typed"
        );
        assert_eq!(c.options, ["/t/clk", "/t/cnt"]);
        let c = complete("examine u1/cn", &paths());
        assert!(c.options.is_empty() || c.options.len() > 1);
        let c = complete("add wave /t/u1/cnt", &paths());
        assert_eq!(c.input, "add wave /t/u1/cnt", "cnt and cnt2 both match");
        assert_eq!(c.options, ["/t/u1/cnt", "/t/u1/cnt2"]);
        let c = complete("add wave clk", &paths()); // a bare name finds its path
        assert_eq!(c.input, "add wave /t/clk");
        assert_eq!(complete("zzz", &paths()).input, "zzz");
        let c = complete("", &paths());
        assert!(c.options.len() > 5, "all commands");
    }

    #[test]
    fn aliases_and_variables() {
        use std::collections::HashMap;
        let vars: HashMap<String, String> = [
            ("clk".to_string(), "/t/clk".to_string()),
            ("c".to_string(), "red".to_string()),
        ]
        .into();
        let aliases: HashMap<String, String> =
            [("aw".to_string(), "add wave -color red".to_string())].into();
        assert_eq!(
            expand("aw $clk", &vars, &aliases).unwrap(),
            "add wave -color red /t/clk"
        );
        assert_eq!(
            expand("wave color $clk ${c}x", &vars, &aliases).unwrap(),
            "wave color /t/clk redx"
        );
        assert_eq!(
            expand("echo {$clk stays}", &vars, &aliases).unwrap(),
            "echo {$clk stays}",
            "braces keep it"
        );
        assert_eq!(
            expand("echo cost $", &vars, &aliases).unwrap(),
            "echo cost $"
        );
        assert!(expand("echo $nope", &vars, &aliases).is_err());
        assert_eq!(
            expand("alias aw something $x", &vars, &aliases).unwrap(),
            "alias aw something $x",
            "alias lines are left alone"
        );
        assert_eq!(
            expand("set k $clk", &vars, &aliases).unwrap(),
            "set k /t/clk",
            "set expands its value"
        );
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
