//! End-to-end UCIS 1.0 XML export from a real simulation.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const DESIGN: &str = "\
module child(input logic a);
  logic b;
  always_comb begin
    if (a) b = 1;
    else b = 0;
  end
endmodule
// module top; this comment must not become the declaration source.
module top;
  typedef enum logic [1:0] {IDLE, RUN, DONE} st_t;
  st_t state, next;
  logic clk = 0, rst = 1, enable = 0, expr = 0, same_line = 0;
  always #1 clk = ~clk;
  always_comb begin
    expr = rst && !enable;
    next = IDLE;
    case (state)
      IDLE: next = RUN;
      RUN:  next = DONE;
      DONE: next = IDLE;
    endcase
  end
  always_ff @(posedge clk) begin
    if (rst || enable) state <= IDLE;
    else state <= next;
  end
  child u_child(.a(enable));
  initial begin
    if (rst) same_line = 1; else same_line = 0; if (enable) same_line = 1; else same_line = 0;
    #2 rst = 0;
    repeat (3) @(posedge clk) begin
      passing: assert (state inside {IDLE, RUN, DONE});
    end
    $finish;
  end
endmodule
";

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_ucis_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(dir: &Path, db: &str) -> Output {
    run_source(dir, db, DESIGN, "--code-coverage=all")
}

fn run_source(dir: &Path, db: &str, design: &str, coverage: &str) -> Output {
    std::fs::write(dir.join("t.sv"), design).unwrap();
    Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(dir)
        .env("XEZIM_COV_DB", dir.join(db))
        .env_remove("XEZIM_CODE_COVERAGE")
        .env_remove("XEZIM_VERBOSE")
        .args(["--simulate", "-s", "top", coverage, "t.sv"])
        .output()
        .expect("run xezim")
}

#[test]
fn writes_ucis_xml_and_keeps_native_json() {
    let dir = scratch("roundtrip");
    let out = run(&dir, "cov.xml");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let xml = std::fs::read_to_string(dir.join("cov.xml")).expect("cov.xml");
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    for required in [
        "<UCIS xmlns=\"UCIS\" ucisVersion=\"1.0\"",
        "<sourceFiles",
        "<historyNodes",
        "<instanceCoverages",
        "<blockCoverage>",
        "<branchCoverage>",
        "metricMode=\"BITWISE_FLAT\"",
        "<fsmCoverage>",
        "stateName=\"IDLE\"",
        "stateValue=\"0\"",
        "<transitionBin>",
        "<assertionCoverage>",
        "assertionKind=\"assert\"",
        "<passBin>",
        "<failBin>",
        "<attemptBin>",
    ] {
        assert!(xml.contains(required), "missing {required}:\n{xml}");
    }
    // A run that reached `$finish` without a terminating severity is a
    // passed test.
    assert!(xml.contains("testStatus=\"true\""), "{xml}");
    // ToggleRow has no declaration location yet; a valid UCIS TOGGLE_OBJECT
    // cannot be fabricated from its name and counters alone.
    assert!(!xml.contains("<toggleCoverage>"), "{xml}");
    assert!(!xml.contains("&state"), "unescaped XML text: {xml}");
    assert!(xml.ends_with("</UCIS>\n"));

    let out = run(&dir, "cov.json");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("cov.json")).expect("cov.json"))
            .expect("native JSON remains valid");
    let scopes = json["code_coverage"]["scopes"].as_array().unwrap();
    assert_eq!(
        json["test_status"],
        serde_json::json!(true),
        "the database records the run outcome: {json}"
    );
    let top = scopes.iter().find(|s| s["scope"] == "top").unwrap();
    let declaration_line = |needle: &str| {
        DESIGN
            .lines()
            .position(|line| line.contains(needle))
            .unwrap() as u64
            + 1
    };
    let top_line = DESIGN
        .lines()
        .position(|line| line.trim() == "module top;")
        .unwrap() as u64
        + 1;
    let child_line = declaration_line("child u_child");
    assert_eq!(top["file"], "t.sv");
    assert_eq!(top["line"], top_line);
    let child = scopes.iter().find(|s| s["scope"] == "top.u_child").unwrap();
    assert_eq!(child["file"], "t.sv");
    assert_eq!(child["line"], child_line);
    let child_instance = xml
        .split("<instanceCoverages name=\"top.u_child\"")
        .nth(1)
        .expect("child UCIS instance");
    assert!(
        child_instance[..child_instance.find("<blockCoverage>").unwrap()].contains(&format!(
            "<id file=\"1\" line=\"{child_line}\" inlineCount=\"1\"/>"
        )),
        "{child_instance}"
    );
    let branch_line = declaration_line("if (rst) same_line = 1;");
    let same_line_branches: Vec<_> = top["branches"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["line"].as_u64() == Some(branch_line))
        .collect();
    assert_eq!(same_line_branches.len(), 2, "{same_line_branches:?}");
    assert_ne!(
        same_line_branches[0]["start"],
        same_line_branches[1]["start"]
    );
    let branch_xml = xml
        .split("<branchCoverage>")
        .nth(1)
        .and_then(|rest| rest.split("</branchCoverage>").next())
        .unwrap();
    assert!(branch_xml.contains(&format!("line=\"{branch_line}\" inlineCount=\"1\"")));
    assert!(branch_xml.contains(&format!("line=\"{branch_line}\" inlineCount=\"2\"")));
    for metric in ["conditions", "expressions"] {
        let rows = top[metric].as_array().unwrap();
        assert!(!rows.is_empty(), "missing native {metric}");
        assert!(
            rows.iter()
                .all(|row| row["text"].as_str().is_some_and(|text| !text.is_empty())),
            "missing expression source text in {rows:?}"
        );
    }
    assert!(!xml.contains("exprString=\"condition\""), "{xml}");
    assert!(!xml.contains("exprString=\"expression\""), "{xml}");
    assert_eq!(top["fsms"][0]["fsm"], "state");
    assert_eq!(top["fsms"][0]["states"][0]["state"], "IDLE");
    assert!(top["fsms"][0]["states"][0]["count"].as_u64().unwrap() > 0);
    assert!(top["toggles"].as_array().is_some_and(|t| !t.is_empty()));
}

#[test]
fn ucis_extension_is_case_insensitive() {
    let dir = scratch("extension");
    let out = run(&dir, "cov.UCIS");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let xml = std::fs::read_to_string(dir.join("cov.UCIS")).unwrap();
    assert!(xml.starts_with("<?xml"));
    assert!(xml.contains("ucisVersion=\"1.0\""));
}

/// Issue #2621: `$fatal` ends the run with a failing status, and the export
/// must not record that run as a passed test.
#[test]
fn fatal_run_is_not_a_passed_test() {
    const FATAL: &str = "\
module top;
  logic a = 0;
  initial begin
    a = 1;
    #1 $fatal(1, \"bad\");
  end
endmodule
";
    let dir = scratch("fatal");
    let out = run_source(&dir, "cov.xml", FATAL, "--code-coverage=stmt");
    assert!(
        !out.status.success(),
        "a $fatal run exits nonzero: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let xml = std::fs::read_to_string(dir.join("cov.xml")).expect("cov.xml");
    assert!(xml.contains("testStatus=\"false\""), "{xml}");
    assert!(!xml.contains("testStatus=\"true\""), "{xml}");

    let out = run_source(&dir, "cov.json", FATAL, "--code-coverage=stmt");
    assert!(!out.status.success());
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("cov.json")).expect("cov.json"))
            .expect("native JSON");
    assert_eq!(json["test_status"], serde_json::json!(false), "{json}");
}
