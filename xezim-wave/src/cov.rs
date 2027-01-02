//! The results file `xezim_cov.json`: assertions and covers, covergroups, code coverage.
//! No GUI code here, so it can be tested.

use crate::json::{self, Json};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    Fail,     // an assert / assume that failed
    NeverHit, // nothing matched: a cover never seen, an assertion never attempted
    Ok,
}

#[derive(Clone, Debug)]
pub struct Assertion {
    pub name: String, // empty when the statement has no label
    pub kind: String, // assert, assume, cover
    pub file: String,
    pub line: u32,
    pub pass: u64,
    pub fail: u64,
}

impl Assertion {
    pub fn status(&self) -> Status {
        // A cover's "fail" counts evaluations where its expression was false: not a failure.
        if self.kind != "cover" && self.fail > 0 {
            Status::Fail
        } else if self.pass == 0 {
            Status::NeverHit
        } else {
            Status::Ok
        }
    }
    pub fn place(&self) -> String {
        let f = self.file.rsplit('/').next().unwrap_or(&self.file);
        format!("{f}:{}", self.line)
    }
    pub fn source(&self) -> String {
        format!("{}:{}", self.file, self.line)
    }
}

#[derive(Clone, Debug)]
pub struct Group {
    pub name: String,
    pub samples: u64,
    pub coverpoints: Vec<(String, u64)>, // distinct values sampled
    pub bins: Vec<(String, u64)>,        // hit count per bin that was written
}

/// covered / total
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Ratio(pub u64, pub u64);

impl Ratio {
    pub fn percent(&self) -> Option<f64> {
        (self.1 > 0).then(|| self.0 as f64 * 100.0 / self.1 as f64)
    }
    pub fn text(&self) -> String {
        match self.percent() {
            Some(p) => format!("{p:.1}% ({}/{})", self.0, self.1),
            None => "-".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Hole {
    pub what: String, // `statement`, `if`, `case: default`, ...
    pub file: String,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub struct Scope {
    pub name: String,
    pub unit: String,
    pub kind: String,
    pub statement: Ratio,
    pub branch: Ratio,
    pub toggle: Ratio,
    pub condition: Ratio,
    pub holes: Vec<Hole>, // statements, branches and condition outcomes never observed
}

impl Scope {
    /// The lowest coverage of the kinds that have anything to cover.
    pub fn worst(&self) -> Ratio {
        [self.statement, self.branch, self.toggle, self.condition]
            .into_iter()
            .filter(|r| r.1 > 0)
            .min_by(|a, b| a.percent().partial_cmp(&b.percent()).unwrap())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Code {
    pub kinds: Vec<String>,
    pub statement: Ratio,
    pub branch: Ratio,
    pub toggle: Ratio,
    pub condition: Ratio,
    pub scopes: Vec<Scope>,
}

#[derive(Clone, Debug, Default)]
pub struct Cov {
    pub version: u64, // another number for each file read: a cache of rows is for one of them
    pub sim_time: u64,
    pub assertions: Vec<Assertion>,
    pub groups: Vec<Group>,
    pub code: Option<Code>,
}

fn ratio(j: &Json) -> Ratio {
    Ratio(j.get("covered").u64(), j.get("total").u64())
}

pub fn parse(text: &str) -> Result<Cov, String> {
    let j = json::parse(text)?;
    if !matches!(j, Json::Obj(_)) {
        return Err("not a coverage file: expected a JSON object".into());
    }
    let assertions = j
        .get("assertions")
        .items()
        .iter()
        .map(|a| Assertion {
            name: a.get("name").str().into(),
            kind: a.get("kind").str().into(),
            file: a.get("file").str().into(),
            line: a.get("line").u64() as u32,
            pass: a.get("pass").u64(),
            fail: a.get("fail").u64(),
        })
        .collect();
    let sorted = |o: &Json| -> Vec<(String, u64)> {
        let mut v: Vec<(String, u64)> = o
            .members()
            .iter()
            .map(|(k, n)| (k.clone(), n.u64()))
            .collect();
        v.sort(); // the file's key order changes from run to run
        v
    };
    let groups = j
        .get("covergroups")
        .items()
        .iter()
        .map(|g| Group {
            name: g.get("name").str().into(),
            samples: g.get("samples").u64(),
            coverpoints: sorted(g.get("coverpoints")),
            bins: sorted(g.get("bins")),
        })
        .collect();
    let cc = j.get("code_coverage");
    let code = (!cc.is_null()).then(|| Code {
        kinds: cc
            .get("kinds")
            .items()
            .iter()
            .map(|k| k.str().to_string())
            .collect(),
        statement: ratio(cc.get("statement")),
        branch: ratio(cc.get("branch")),
        toggle: ratio(cc.get("toggle")),
        condition: ratio(cc.get("condition")),
        scopes: cc.get("scopes").items().iter().map(scope).collect(),
    });
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    Ok(Cov {
        version: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        sim_time: j.get("sim_time").u64(),
        assertions,
        groups,
        code,
    })
}

const MAX_HOLES: usize = 500; // per scope: a big design lists every statement

fn scope(s: &Json) -> Scope {
    let mut holes = vec![];
    for st in s
        .get("statements")
        .items()
        .iter()
        .filter(|x| x.get("count").u64() == 0)
    {
        holes.push(Hole {
            what: st.get("kind").str().into(),
            file: st.get("file").str().into(),
            line: st.get("line").u64() as u32,
        });
    }
    for b in s.get("branches").items() {
        for arm in b
            .get("arms")
            .items()
            .iter()
            .filter(|x| x.get("count").u64() == 0)
        {
            holes.push(Hole {
                what: format!("{}: {}", b.get("kind").str(), arm.get("arm").str()),
                file: b.get("file").str().into(),
                line: arm.get("line").u64() as u32,
            });
        }
    }
    for condition in s.get("conditions").items() {
        for outcome in ["true", "false"] {
            if condition.get(outcome).u64() == 0 {
                holes.push(Hole {
                    what: format!("{} condition: {outcome}", condition.get("kind").str()),
                    file: condition.get("file").str().into(),
                    line: condition.get("line").u64() as u32,
                });
            }
        }
    }
    holes.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    holes.truncate(MAX_HOLES);
    Scope {
        name: s.get("scope").str().into(),
        unit: s.get("design_unit").str().into(),
        kind: s.get("kind").str().into(),
        statement: ratio(s.get("statement")),
        branch: ratio(s.get("branch")),
        toggle: ratio(s.get("toggle")),
        condition: ratio(s.get("condition")),
        holes,
    }
}

impl Cov {
    pub fn counts(&self) -> (u64, u64, usize) {
        let pass = self.assertions.iter().map(|a| a.pass).sum();
        let fails = self
            .assertions
            .iter()
            .filter(|a| a.status() == Status::Fail)
            .count() as u64;
        let never = self
            .assertions
            .iter()
            .filter(|a| a.kind == "cover" && a.status() == Status::NeverHit)
            .count();
        (pass, fails, never)
    }

    /// A plain-text summary for a chat or a ticket: the failures, the covers never hit, the
    /// code coverage and the scopes that are furthest from full.
    pub fn report(&self) -> String {
        let (pass, fails, never) = self.counts();
        let mut t = format!(
            "coverage report (sim time {})\n{} assertion sites, {pass} passes, {fails} failing, {never} covers never hit\n",
            self.sim_time,
            self.assertions.len()
        );
        for a in &self.assertions {
            let what = match a.status() {
                Status::Fail => "FAIL ",
                Status::NeverHit if a.kind == "cover" => "NEVER ",
                _ => continue,
            };
            let name = if a.name.is_empty() {
                "(unnamed)"
            } else {
                &a.name
            };
            t += &format!("  {what}{name} {} {}\n", a.kind, a.place());
        }
        if let Some(code) = &self.code {
            t += &format!(
                "code: statement {}, branch {}, toggle {}, condition {}\n",
                code.statement.text(),
                code.branch.text(),
                code.toggle.text(),
                code.condition.text()
            );
            let mut worst: Vec<&Scope> = code.scopes.iter().filter(|s| s.worst().1 > 0).collect();
            worst.sort_by(|a, b| {
                a.worst()
                    .percent()
                    .partial_cmp(&b.worst().percent())
                    .unwrap()
            });
            for s in worst
                .iter()
                .take(10)
                .filter(|s| s.worst().percent() < Some(100.0))
            {
                t += &format!("  {} [{}] worst {}\n", s.name, s.unit, s.worst().text());
            }
        }
        t
    }

    /// Labels of the assertions that failed: their failures are in the log under that scope.
    pub fn failing_names(&self) -> std::collections::HashSet<String> {
        self.assertions
            .iter()
            .filter(|a| a.status() == Status::Fail && !a.name.is_empty())
            .map(|a| a.name.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{
      "sim_time": 120, "assertion_sites": 4,
      "assertions": [
        {"name": "p_five", "file": "/x/af.sv", "line": 5, "kind": "assert", "pass": 11, "fail": 1},
        {"file": "/x/af.sv", "line": 8, "kind": "assert", "pass": 0, "fail": 0},
        {"name": "c_big", "file": "/x/af.sv", "line": 6, "kind": "cover", "pass": 1, "fail": 9},
        {"name": "c_never", "file": "/x/af.sv", "line": 7, "kind": "cover", "pass": 0, "fail": 3}
      ],
      "covergroups": [{"name": "cg", "samples": 4, "coverpoints": {"b": 2, "a": 1}, "bins": {"a.hi": 2, "a.lo": 1}}],
      "code_coverage": {"kinds": ["statement","branch"],
        "statement": {"covered": 1, "total": 2, "percent": 50.0},
        "branch": {"covered": 0, "total": 0, "percent": null},
        "scopes": [{"scope": "t", "design_unit": "t", "kind": "instance",
          "statement": {"covered": 1, "total": 2}, "branch": {"covered": 1, "total": 2},
          "statements": [{"file": "a.sv", "line": 9, "kind": "always", "count": 4}, {"file": "a.sv", "line": 4, "kind": "assign", "count": 0}],
          "branches": [{"file": "a.sv", "line": 6, "kind": "if", "arms": [{"line": 6, "arm": "if", "count": 3}, {"line": 7, "arm": "else (implicit)", "count": 0}]}]}]}
    }"#;

    #[test]
    fn scope_reports_missing_condition_outcomes() {
        let row = crate::json::parse(r#"{
            "condition":{"covered":1,"total":2},
            "conditions":[{"file":"a.sv","line":4,"kind":"if","true":2,"false":0}]
        }"#).unwrap();
        let scope = scope(&row);
        assert_eq!(scope.worst().percent(), Some(50.0));
        assert_eq!(scope.holes.len(), 1);
        assert_eq!(scope.holes[0].what, "if condition: false");
    }

    #[test]
    fn reads_assertions_groups_and_code_coverage() {
        let c = parse(FILE).unwrap();
        assert_eq!(c.sim_time, 120);
        let st: Vec<Status> = c.assertions.iter().map(Assertion::status).collect();
        // a cover's "fail" is not a failure; an unattempted assert is never hit
        assert_eq!(
            st,
            [Status::Fail, Status::NeverHit, Status::Ok, Status::NeverHit]
        );
        assert_eq!(
            c.counts(),
            (12, 1, 1),
            "12 passes, one failure, one cover never seen"
        );
        assert_eq!(
            c.failing_names().into_iter().collect::<Vec<_>>(),
            ["p_five"]
        );
        assert_eq!(c.assertions[0].place(), "af.sv:5");
        assert_eq!(c.assertions[0].source(), "/x/af.sv:5");
        let g = &c.groups[0];
        assert_eq!((g.name.as_str(), g.samples), ("cg", 4));
        assert_eq!(
            g.bins,
            [("a.hi".to_string(), 2), ("a.lo".to_string(), 1)],
            "sorted"
        );
        let code = c.code.unwrap();
        assert_eq!(code.statement, Ratio(1, 2));
        assert_eq!(code.statement.text(), "50.0% (1/2)");
        assert_eq!(code.branch.text(), "-", "no branches: no percentage");
        let s = &code.scopes[0];
        let holes: Vec<(String, u32)> = s.holes.iter().map(|h| (h.what.clone(), h.line)).collect();
        assert_eq!(
            holes,
            [
                ("assign".to_string(), 4),
                ("if: else (implicit)".to_string(), 7)
            ]
        );
    }

    #[test]
    fn a_run_without_code_coverage_or_groups_reads_too() {
        let c = parse(r#"{"sim_time": 5, "assertions": [], "covergroups": []}"#).unwrap();
        assert!(c.code.is_none() && c.groups.is_empty());
        assert!(parse("[]").is_err() && parse("{").is_err());
    }
}

#[cfg(test)]
mod real_file {
    use super::*;

    /// The file the real simulator writes, not one made up here.
    #[test]
    fn the_real_results_file_reads() {
        let (json, _) = crate::testutil::assert_run();
        let c = parse(&std::fs::read_to_string(json).unwrap()).unwrap();
        let by = |n: &str| {
            c.assertions
                .iter()
                .find(|a| a.name == n)
                .unwrap_or_else(|| panic!("no {n}: {:?}", c.assertions))
                .status()
        };
        assert_eq!(by("p_five"), Status::Fail);
        assert_eq!(by("p_ok"), Status::Ok);
        assert_eq!(by("c_big"), Status::Ok);
        assert_eq!(by("c_never"), Status::NeverHit);
        assert!(
            c.assertions
                .iter()
                .any(|a| a.name.is_empty() && a.status() == Status::Fail),
            "the unlabelled immediate assert failed at a == 7"
        );
        assert_eq!(c.groups.len(), 1);
        assert!(c.groups[0].samples > 0 && !c.groups[0].bins.is_empty());
        let code = c.code.expect("--code-coverage adds the code section");
        assert!(code.statement.1 > 0 && !code.scopes.is_empty(), "{code:?}");
        assert!(
            code.scopes.iter().any(|s| !s.holes.is_empty()),
            "something never ran (op never changes)"
        );
    }

    #[test]
    fn the_report_names_failures_never_hit_covers_and_the_worst_scopes() {
        let a = |name: &str, kind: &str, pass, fail| Assertion {
            name: name.into(),
            kind: kind.into(),
            file: "/x/a.sv".into(),
            line: 4,
            pass,
            fail,
        };
        let sc = |name: &str, covered| Scope {
            name: name.into(),
            unit: "u".into(),
            kind: "instance".into(),
            statement: Ratio(covered, 10),
            branch: Ratio::default(),
            toggle: Ratio::default(),
            condition: Ratio::default(),
            holes: vec![],
        };
        let c = Cov {
            assertions: vec![
                a("bad", "assert", 5, 2),
                a("", "assert", 1, 1),
                a("c_never", "cover", 0, 7),
                a("ok", "assert", 3, 0),
            ],
            code: Some(Code {
                statement: Ratio(15, 20),
                scopes: vec![sc("t.full", 10), sc("t.half", 5)],
                ..Default::default()
            }),
            ..Default::default()
        };
        let r = c.report();
        assert!(r.contains("2 failing, 1 covers never hit"), "{r}");
        assert!(
            r.contains("FAIL bad assert a.sv:4") && r.contains("FAIL (unnamed)"),
            "{r}"
        );
        assert!(r.contains("NEVER c_never") && !r.contains("ok "), "{r}");
        assert!(
            r.contains("t.half [u] worst 50.0%") && !r.contains("t.full"),
            "{r}"
        );
        assert_eq!(c.code.unwrap().scopes[1].worst(), Ratio(5, 10));
    }
}
