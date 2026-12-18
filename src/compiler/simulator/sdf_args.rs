//! IEEE 1800-2023 §32.9: the `scale_factors`, `scale_type` and `log_file`
//! arguments of `$sdf_annotate`.
//!
//! `scale_factors` is a `"min:typ:max"` string of three positive reals that
//! multiply the SDF values before `mtm_spec` picks one. `scale_type`
//! (Table 32-6) says which values they multiply: `FROM_MTM`, the default,
//! scales each of the three by its own factor; `FROM_MINIMUM`,
//! `FROM_TYPICAL` and `FROM_MAXIMUM` take that one value and build all
//! three from it. `log_file` receives one line for each annotated construct.
use super::sdf::{DelaySelect, DelayTriple, SdfDelay, SdfFile, SdfTimingPort};
use std::fmt::Write as _;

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
    let parts: Vec<f64> = text
        .split(':')
        .map(|p| {
            p.trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| if v == 0.0 { 0.0 } else { v })
        })
        .collect::<Option<_>>()?;
    <[f64; 3]>::try_from(parts).ok()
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

/// Return `sdf` with every delay and timing-check value scaled.
pub(super) fn scale_sdf(sdf: &SdfFile, f: [f64; 3], ty: ScaleType) -> SdfFile {
    let scale = |vs: &[DelayTriple]| vs.iter().map(|t| scale_triple(t, f, ty)).collect();
    let mut out = sdf.clone();
    for cell in &mut out.cells {
        for d in &mut cell.delays {
            match d {
                SdfDelay::IoPath { values, .. } | SdfDelay::Interconnect { values, .. } => {
                    *values = scale(values);
                }
                SdfDelay::TimingCheck { values, .. } => {
                    *values = values
                        .iter()
                        .map(|v| v.as_ref().map(|t| scale_triple(t, f, ty)))
                        .collect();
                }
            }
        }
    }
    out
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
pub(super) fn annotation_log(sdf: &SdfFile, scope: &str, select: DelaySelect) -> String {
    let mut log = String::new();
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
            let _ = writeln!(
                log,
                "{} ({}): {what} = {}",
                inst,
                cell.cell_type,
                values.join(" ")
            );
        }
    }
    log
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
