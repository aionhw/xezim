//! IEEE 1800-2023 §32.9: the `scale_factors`, `scale_type` and `log_file`
//! arguments of `$sdf_annotate`.
//!
//! `scale_factors` is a `"min:typ:max"` string of three non-negative reals that
//! multiply the SDF values before `mtm_spec` picks one. `scale_type`
//! (Table 32-6) says which values they multiply: `FROM_MTM`, the default,
//! scales each of the three by its own factor; `FROM_MINIMUM`,
//! `FROM_TYPICAL` and `FROM_MAXIMUM` take that one value and build all
//! three from it. `log_file` receives one line for each annotated construct.
use super::sdf::{DelaySelect, DelayTriple, SdfDelay, SdfFile, SdfTimingPort};
use std::io::{self, Write};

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

/// Scale delays and timing checks in place so a large SDF stays one copy.
pub(super) fn scale_sdf(sdf: &mut SdfFile, f: [f64; 3], ty: ScaleType) {
    for cell in &mut sdf.cells {
        for d in &mut cell.delays {
            match d {
                SdfDelay::IoPath { values, .. } | SdfDelay::Interconnect { values, .. } => {
                    for value in values {
                        *value = scale_triple(value, f, ty);
                    }
                }
                SdfDelay::PathPulse { values, percent: false, .. } => {
                    for value in values {
                        *value = scale_triple(value, f, ty);
                    }
                }
                SdfDelay::PathPulse { percent: true, .. } => {}
                SdfDelay::TimingCheck { values, .. } => {
                    for value in values.iter_mut().flatten() {
                        *value = scale_triple(value, f, ty);
                    }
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
}
