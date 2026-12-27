//! IEEE 1800-2023 §32.9: the `config_file`, `scale_factors`, `scale_type` and
//! `log_file` arguments of `$sdf_annotate`.
//!
//! `scale_factors` is a `"min:typ:max"` string of three non-negative reals that
//! multiply the SDF values before `mtm_spec` picks one. `scale_type`
//! (Table 32-6) says which values they multiply: `FROM_MTM`, the default,
//! scales each of the three by its own factor; `FROM_MINIMUM`,
//! `FROM_TYPICAL` and `FROM_MAXIMUM` take that one value and build all
//! three from it. `log_file` receives one line for each annotated construct.
use super::sdf::{DelaySelect, DelayTriple, SdfDelay, SdfFile, SdfTimingPort};
use std::io::{self, Write};
use std::sync::Arc;
use xezim_core::hasher::HashMap;

/// Which SDF value the scale factors apply to (Table 32-6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScaleType {
    Mtm,
    Min,
    Typ,
    Max,
}

/// Parse `"min:typ:max"`: three finite, non-negative reals.
pub(super) fn parse_scale_factors(text: &str) -> Option<[f64; 3]> {
    let mut parts = text.split(':');
    let mut factors = [1.0; 3];
    for factor in &mut factors {
        *factor = parts
            .next()?
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite() && *value >= 0.0)
            .map(|value| if value == 0.0 { 0.0 } else { value })?;
    }
    parts.next().is_none().then_some(factors)
}

/// Parse a `scale_type` keyword, in any letter case.
pub(super) fn parse_scale_type(text: &str) -> Option<ScaleType> {
    match text.trim().to_ascii_uppercase().as_str() {
        "FROM_MTM" => Some(ScaleType::Mtm),
        "FROM_MINIMUM" => Some(ScaleType::Min),
        "FROM_TYPICAL" => Some(ScaleType::Typ),
        "FROM_MAXIMUM" => Some(ScaleType::Max),
        _ => None,
    }
}

/// The keywords of a configuration file that §32.9 names; the arguments of
/// the call override them.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Config {
    pub(super) mtm_spec: String,
    pub(super) scale_factors: String,
    pub(super) scale_type: String,
    /// Keywords that are not read.
    pub(super) unknown: Vec<String>,
}

/// Parse `KEYWORD = value ;` statements with `//` and `/* */` comments. The
/// value may stand in quotes, and the `=` may be left out.
pub(super) fn parse_config(text: &str) -> Config {
    let mut plain = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("//").into_iter().chain(rest.find("/*")).min() {
        plain.push_str(&rest[..at]);
        plain.push(' ');
        let end = if rest[at..].starts_with("//") {
            rest[at..].find('\n')
        } else {
            rest[at + 2..].find("*/").map(|e| e + 4)
        };
        rest = end.map_or("", |e| &rest[at + e..]);
    }
    plain.push_str(rest);
    let mut config = Config::default();
    for statement in plain.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let (keyword, value) = statement
            .split_once(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or((statement, ""));
        let value = value
            .trim_start_matches(|c: char| c == '=' || c.is_whitespace())
            .trim()
            .trim_matches('"')
            .to_string();
        match keyword.to_ascii_uppercase().as_str() {
            "MTM_SPEC" => config.mtm_spec = value,
            "SCALE_FACTORS" => config.scale_factors = value,
            "SCALE_TYPE" => config.scale_type = value,
            _ => config.unknown.push(keyword.to_string()),
        }
    }
    config
}

fn scale_triple(t: &DelayTriple, f: [f64; 3], ty: ScaleType) -> DelayTriple {
    let [lo, mid, hi] = match ty {
        ScaleType::Mtm => [t.min, t.typ, t.max],
        ScaleType::Min => [t.min; 3],
        ScaleType::Typ => [t.typ; 3],
        ScaleType::Max => [t.max; 3],
    };
    DelayTriple {
        min: lo.map(|v| v * f[0]),
        typ: mid.map(|v| v * f[1]),
        max: hi.map(|v| v * f[2]),
    }
}

/// Transform each interned list once. A list shared with an unscaled
/// PATHPULSE percentage or another file must retain its original values there.
fn scale_list<T: Clone>(
    values: &mut Arc<Vec<T>>,
    scaled: &mut HashMap<*const Vec<T>, Arc<Vec<T>>>,
    scale: impl FnOnce(&mut [T]),
) {
    let key = Arc::as_ptr(values);
    if let Some(done) = scaled.get(&key) {
        *values = Arc::clone(done);
    } else if let Some(unique) = Arc::get_mut(values) {
        scale(unique);
    } else {
        let mut copy = values.as_ref().clone();
        scale(&mut copy);
        *values = Arc::new(copy);
        scaled.insert(key, Arc::clone(values));
    }
}

/// §32: all entries of one annotation share the same scale factors.
pub(super) fn scale_sdf(sdf: &mut SdfFile, f: [f64; 3], ty: ScaleType) {
    let mut delays = HashMap::default();
    let mut checks = HashMap::default();
    for cell in &mut sdf.cells {
        for d in &mut cell.delays {
            match d {
                SdfDelay::IoPath { values, .. }
                | SdfDelay::Interconnect { values, .. }
                | SdfDelay::PathPulse { values, percent: false, .. } => {
                    scale_list(values, &mut delays, |list| {
                        for value in list {
                            *value = scale_triple(value, f, ty);
                        }
                    });
                }
                SdfDelay::PathPulse { percent: true, .. } => {}
                SdfDelay::TimingCheck { values, .. } => {
                    scale_list(values, &mut checks, |list| {
                        for value in list.iter_mut().flatten() {
                            *value = scale_triple(value, f, ty);
                        }
                    });
                }
            }
        }
    }
}

fn port_text(p: &SdfTimingPort) -> String {
    let base = match &p.edge {
        Some(e) => format!("({e} {})", p.port),
        None => p.port.clone(),
    };
    match &p.cond {
        Some(c) => format!("(COND {c} {base})"),
        None => base,
    }
}

fn picked(select: DelaySelect, t: &DelayTriple) -> String {
    select
        .pick(t)
        .map_or_else(|| "()".to_string(), |v| v.to_string())
}

/// One line per annotated construct: the instance (under `scope`), the
/// construct with its ports, and the values `select` picked after scaling.
pub(super) fn write_annotation_log(
    out: &mut impl Write,
    sdf: &SdfFile,
    scope: &str,
    select: DelaySelect,
) -> io::Result<()> {
    for cell in &sdf.cells {
        let inst = match (scope.is_empty(), cell.instance.is_empty()) {
            (true, _) => cell.instance.clone(),
            (false, true) => scope.to_string(),
            (false, false) => format!("{scope}.{}", cell.instance),
        };
        for d in &cell.delays {
            let (what, values) = match d {
                SdfDelay::IoPath {
                    input,
                    output,
                    values,
                    ..
                } => (
                    format!("IOPATH {} {output}", port_text(input)),
                    values.iter().map(|t| picked(select, t)).collect::<Vec<_>>(),
                ),
                SdfDelay::Interconnect {
                    source,
                    dest,
                    values,
                    ..
                } => (
                    format!("INTERCONNECT {source} {dest}"),
                    values.iter().map(|t| picked(select, t)).collect(),
                ),
                SdfDelay::PathPulse {
                    input,
                    output,
                    values,
                    percent,
                } => (
                    format!(
                        "{} {input} {output}",
                        if *percent { "PATHPULSEPERCENT" } else { "PATHPULSE" }
                    ),
                    values.iter().map(|t| picked(select, t)).collect(),
                ),
                SdfDelay::TimingCheck {
                    kind,
                    ports,
                    values,
                } => (
                    format!(
                        "{kind} {}",
                        ports.iter().map(port_text).collect::<Vec<_>>().join(" ")
                    ),
                    values
                        .iter()
                        .map(|v| {
                            v.as_ref()
                                .map_or_else(|| "()".to_string(), |t| picked(select, t))
                        })
                        .collect(),
                ),
            };
            writeln!(
                out,
                "{} ({}): {what} = {}",
                inst,
                cell.cell_type,
                values.join(" ")
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triple(a: f64, b: f64, c: f64) -> DelayTriple {
        DelayTriple {
            min: Some(a),
            typ: Some(b),
            max: Some(c),
        }
    }

    #[test]
    fn scale_factors_need_three_non_negative_reals() {
        assert_eq!(parse_scale_factors("1:2.5:3"), Some([1.0, 2.5, 3.0]));
        assert_eq!(parse_scale_factors("1:2"), None);
        assert_eq!(parse_scale_factors("1:x:3"), None);
        assert_eq!(parse_scale_factors("1:-2:3"), None);
        assert_eq!(parse_scale_factors(""), None);
    }

    #[test]
    fn configuration_keywords() {
        let text = "// MTM_SPEC = MINIMUM;\nmtm_spec = MAXIMUM; /* SCALE_TYPE\n */\n\
                    SCALE_FACTORS=\"1:2:3\";\nSCALE_TYPE FROM_MTM;\nMODULE m { };";
        let want = Config {
            mtm_spec: "MAXIMUM".into(),
            scale_factors: "1:2:3".into(),
            scale_type: "FROM_MTM".into(),
            unknown: vec!["MODULE".into()],
        };
        assert_eq!(parse_config(text), want);
        assert_eq!(parse_config("/* open"), Config::default());
    }

    #[test]
    fn scale_type_keywords() {
        assert_eq!(parse_scale_type("from_mtm"), Some(ScaleType::Mtm));
        assert_eq!(parse_scale_type("FROM_MAXIMUM"), Some(ScaleType::Max));
        assert_eq!(parse_scale_type("FROM_NOWHERE"), None);
    }

    #[test]
    fn triples_scale_per_table_32_6() {
        let t = triple(1.0, 2.0, 3.0);
        let f = [2.0, 3.0, 4.0];
        let r = scale_triple(&t, f, ScaleType::Mtm);
        assert_eq!((r.min, r.typ, r.max), (Some(2.0), Some(6.0), Some(12.0)));
        let r = scale_triple(&t, f, ScaleType::Typ);
        assert_eq!((r.min, r.typ, r.max), (Some(4.0), Some(6.0), Some(8.0)));
        let empty = DelayTriple {
            min: None,
            typ: None,
            max: None,
        };
        let r = scale_triple(&empty, f, ScaleType::Min);
        assert_eq!((r.min, r.typ, r.max), (None, None, None));
    }

    /// §32: sharing must survive scaling, including the last reference.
    #[test]
    fn repeated_delay_lists_scale_once() {
        let mut sdf = xezim_core::sdf::parse_sdf(r#"(DELAYFILE (SDFVERSION "3.0")
          (CELL (CELLTYPE "BUF") (INSTANCE a) (DELAY (ABSOLUTE (IOPATH i o (2)))))
          (CELL (CELLTYPE "BUF") (INSTANCE b) (DELAY (ABSOLUTE (IOPATH i o (2))))))"#).unwrap();
        scale_sdf(&mut sdf, [3.0; 3], ScaleType::Mtm);
        let lists: Vec<_> = sdf.cells.iter().map(|cell| {
            let SdfDelay::IoPath { values, .. } = &cell.delays[0] else { panic!() };
            values
        }).collect();
        assert!(Arc::ptr_eq(lists[0], lists[1]));
        assert_eq!(lists[1][0].typ, Some(6.0));
    }
}
