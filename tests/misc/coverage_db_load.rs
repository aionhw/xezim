//! IEEE 1800-2023 §19.9: `$set_coverage_db_name` names the results file and
//! `$load_coverage_db` adds the covergroup coverage of an earlier run.
use serde_json::Value;
use std::path::Path;
use std::process::Command;

fn run(dir: &Path, sv: &str, args: &[&str]) -> (Vec<String>, String) {
    std::fs::write(dir.join("t.sv"), sv).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(dir)
        .env_remove("XEZIM_COV_DB")
        .args(["-s", "tb"])
        .args(args)
        .arg("t.sv")
        .output()
        .expect("run xezim");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = text
        .lines()
        .filter_map(|l| l.strip_prefix("C ").map(str::to_string))
        .collect();
    (lines, text)
}

const DESIGN: &str = "\
module tb;
  logic [1:0] x;
  covergroup cg;
    p: coverpoint x { bins v[] = {[0:3]}; }
    q: coverpoint x;
  endgroup
  cg a = new, b = new;
  string load, name;
  initial begin
    if ($value$plusargs(\"name=%s\", name)) $set_coverage_db_name(name);
    if ($value$plusargs(\"load=%s\", load)) $load_coverage_db(load);
    void'($value$plusargs(\"x=%d\", x));
    a.sample();
    $display(\"C %.1f %.1f %.1f\", cg::get_coverage(), a.get_inst_coverage(), $get_coverage());
    $finish;
  end
endmodule";

fn run_source(dir: &Path, src: &str, args: &[&str]) -> String {
    std::fs::write(dir.join("t.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(dir)
        .env_remove("XEZIM_COV_DB")
        .args(args)
        .arg("t.sv")
        .output()
        .expect("run xezim");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn db_counts(dir: &Path, file: &str, key: &str) -> Vec<u64> {
    let text = std::fs::read_to_string(dir.join(file)).expect("coverage database");
    let root: Value = serde_json::from_str(&text).expect("coverage database parses");
    root["xezim_counts"][key]
        .as_array()
        .unwrap_or_else(|| panic!("missing {key} in {text}"))
        .iter()
        .map(|v| v.as_u64().expect("count is u64"))
        .collect()
}

#[test]
fn loaded_code_coverage_counts_add_for_branch_condition_expression() {
    let dir = std::env::temp_dir().join(format!("xezim_cov_db_code_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = "\
module tb;
  logic [1:0] x;
  bit y;
  string load = \"\", name = \"\";
  initial begin
    void'($value$plusargs(\"x=%d\", x));
    void'($value$plusargs(\"load=%s\", load));
    void'($value$plusargs(\"name=%s\", name));
    $load_coverage_db(load);
    $set_coverage_db_name(name);
    if (x == 0) y = 1; else y = 0;
    y = x > 1;
    $finish;
  end
endmodule";

    let first = run_source(
        &dir,
        src,
        &[
            "--code-coverage=branch,condition,expression",
            "+name=one.json",
            "+x=0",
        ],
    );
    assert!(dir.join("one.json").is_file(), "{first}");
    let second = run_source(
        &dir,
        src,
        &[
            "--code-coverage=branch,condition,expression",
            "+load=one.json",
            "+name=two.json",
            "+x=2",
        ],
    );
    assert!(dir.join("two.json").is_file(), "{second}");
    let third = run_source(
        &dir,
        src,
        &[
            "--code-coverage=branch,condition,expression",
            "+name=three.json",
            "+x=2",
        ],
    );
    assert!(dir.join("three.json").is_file(), "{third}");

    for key in ["branches", "conditions", "expressions"] {
        let first = db_counts(&dir, "one.json", key);
        let second = db_counts(&dir, "two.json", key);
        let third = db_counts(&dir, "three.json", key);
        assert_eq!(second.len(), first.len(), "{key} layout changed");
        assert_eq!(second.len(), third.len(), "{key} layout changed");
        for ((first, second), third) in first.iter().zip(&second).zip(&third) {
            assert_eq!(
                *second,
                *first + *third,
                "{key}: {first:?} {second:?} {third:?}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn loaded_fsm_transition_counts_add() {
    let dir = std::env::temp_dir().join(format!("xezim_cov_db_fsm_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = "\
module top;
  typedef enum logic [1:0] {IDLE, RUN, DONE} st_t;
  st_t state, next;
  logic clk = 0, rst = 1;
  string load = \"\", name = \"\";
  always #1 clk = ~clk;
  always_comb begin
    next = IDLE;
    case (state)
      IDLE: next = RUN;
      RUN:  next = DONE;
      DONE: next = IDLE;
    endcase
  end
  always_ff @(posedge clk)
    if (rst) state <= IDLE;
    else state <= next;
  initial begin
    void'($value$plusargs(\"load=%s\", load));
    void'($value$plusargs(\"name=%s\", name));
    $load_coverage_db(load);
    $set_coverage_db_name(name);
    #2 rst = 0;
    repeat (1) @(posedge clk);
    $finish;
  end
endmodule";

    let first_args = [
        "--simulate",
        "-s",
        "top",
        "--code-coverage=fsm",
        "+name=one.json",
    ];
    run_source(&dir, src, &first_args);
    let second_args = [
        "--simulate",
        "-s",
        "top",
        "--code-coverage=fsm",
        "+load=one.json",
        "+name=two.json",
    ];
    run_source(&dir, src, &second_args);
    let third_args = [
        "--simulate",
        "-s",
        "top",
        "--code-coverage=fsm",
        "+name=three.json",
    ];
    run_source(&dir, src, &third_args);

    let first = db_counts(&dir, "one.json", "fsm_transitions");
    let second = db_counts(&dir, "two.json", "fsm_transitions");
    let third = db_counts(&dir, "three.json", "fsm_transitions");
    assert_eq!(second.len(), first.len(), "transition layout changed");
    assert_eq!(second.len(), third.len(), "transition layout changed");
    assert_eq!(first.iter().sum::<u64>(), 1, "{first:?}");
    for ((first, second), third) in first.iter().zip(&second).zip(&third) {
        assert_eq!(*second, *first + *third, "{first:?} {second:?} {third:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn loaded_covergroup_coverage_adds_to_type_coverage() {
    let dir = std::env::temp_dir().join(format!("xezim_cov_db_load_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // One of four bins of `a`, none of `b`.
    let first = run(&dir, DESIGN, &["+name=one.json", "+x=1"]);
    assert_eq!(first.0, ["12.5 25.0 12.5"], "{}", first.1);
    assert!(dir.join("one.json").is_file());
    assert!(!dir.join("xezim_cov.json").exists());
    // Another bin of `a`; the instance's own coverage stays its own.
    let second = run(&dir, DESIGN, &["+load=one.json", "+name=two.json", "+x=2"]);
    assert_eq!(second.0, ["25.0 25.0 25.0"], "{}", second.1);
    // The second file is cumulative, and a repeated value adds no bin.
    let third = run(
        &dir,
        DESIGN,
        &["+load=two.json", "+name=three.json", "+x=2"],
    );
    assert_eq!(third.0, ["25.0 25.0 25.0"], "{}", third.1);
    let bad = run(&dir, DESIGN, &["+load=absent.json", "+x=2"]);
    assert_eq!(bad.0, ["12.5 25.0 12.5"], "{}", bad.1);
    assert!(
        bad.1
            .contains("$load_coverage_db: cannot load 'absent.json'"),
        "{}",
        bad.1
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn full_load_validates_all_groups_before_merging_any() {
    let dir = std::env::temp_dir().join(format!("xezim_cov_atomic_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = r#"
module tb;
  bit x, y;
  string load, name;
  initial begin
    void'($value$plusargs("load=%s", load));
    void'($value$plusargs("name=%s", name));
    $load_coverage_db(load);
    $set_coverage_db_name(name);
    if (x) y = 1; else y = 0;
    y = x == 0;
    $finish;
  end
endmodule"#;
    let flags = "--code-coverage=statement,branch,condition,expression";
    run_source(&dir, src, &[flags, "+name=base.json"]);
    let mut db: Value = serde_json::from_slice(&std::fs::read(dir.join("base.json")).unwrap()).unwrap();
    db["xezim_counts"]["expressions"].as_array_mut().unwrap().push(Value::from(1));
    std::fs::write(dir.join("bad.json"), serde_json::to_vec(&db).unwrap()).unwrap();
    let msg = run_source(&dir, src, &[flags, "+name=rejected.json", "+load=bad.json"]);
    assert!(msg.contains("cannot load 'bad.json'"), "{msg}");
    run_source(&dir, src, &[flags, "+name=merged.json", "+load=base.json"]);
    for key in ["statements", "branches", "conditions", "expressions"] {
        let base = db_counts(&dir, "base.json", key);
        assert!(base.iter().any(|&v| v > 0), "{key}");
        assert_eq!(db_counts(&dir, "rejected.json", key), base, "{key}");
        let doubled: Vec<_> = base.iter().map(|n| n * 2).collect();
        assert_eq!(db_counts(&dir, "merged.json", key), doubled, "{key}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// IEEE 1800 §19.9: `$load_coverage_db` is normally called at the start of an
/// `initial` block, before the testbench constructs its covergroups. Saved
/// group rows must wait for their covergroup type instead of rejecting the
/// whole database (which also drops statement/assertion counts).
#[test]
fn load_before_covergroup_instantiation_applies_to_later_instances() {
    let dir = std::env::temp_dir().join(format!("xezim_cov_early_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = r#"
module top;
  bit [1:0] x;
  bit y;
  covergroup cg;
    cp: coverpoint x { bins b[] = {[0:3]}; }
  endgroup
  cg c;
  string load = "", name = "";
  initial begin
    void'($value$plusargs("load=%s", load));
    void'($value$plusargs("name=%s", name));
    if (load != "") $load_coverage_db(load);
    if (name != "") $set_coverage_db_name(name);
    c = new;
    if ($test$plusargs("first")) begin
      x = 0; c.sample(); x = 1; c.sample();
    end else begin
      x = 2; c.sample();
    end
    y = x > 1;
    $display("C %.2f", cg::get_coverage());
    $finish;
  end
endmodule"#;
    let first = run_source(
        &dir,
        src,
        &[
            "--code-coverage=statement",
            "-s",
            "top",
            "+first",
            "+name=run.db",
        ],
    );
    assert!(first.contains("C 50.00"), "{first}");
    assert!(dir.join("run.db").is_file(), "{first}");

    let early = run_source(
        &dir,
        src,
        &[
            "--code-coverage=statement",
            "-s",
            "top",
            "+early",
            "+load=run.db",
            "+name=early.db",
        ],
    );
    assert!(
        !early.contains("$load_coverage_db: cannot load"),
        "§19.9: loading before `c = new` must succeed: {early}"
    );
    assert!(early.contains("C 75.00"), "{early}");
    let late = run_source(
        &dir,
        src,
        &[
            "--code-coverage=statement",
            "-s",
            "top",
            "+late",
            "+load=run.db",
            "+name=late.db",
        ],
    );
    assert!(late.contains("C 75.00"), "{late}");
    assert_eq!(
        db_counts(&dir, "early.db", "statements"),
        db_counts(&dir, "late.db", "statements"),
        "early load must retain the saved statement counts"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Saved groups are matched by covergroup type name, so instances constructed
/// in a different order than the saved database still receive their own rows.
#[test]
fn early_load_matches_groups_by_covergroup_name() {
    let dir = std::env::temp_dir().join(format!("xezim_cov_early_names_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = r#"
module top;
  bit [1:0] x;
  covergroup cg1; cp: coverpoint x { bins b[] = {[0:3]}; } endgroup
  covergroup cg2; cp: coverpoint x { bins b[] = {[0:1]}; } endgroup
  cg1 a1;
  cg2 a2;
  string load = "", name = "";
  initial begin
    void'($value$plusargs("load=%s", load));
    void'($value$plusargs("name=%s", name));
    if (load != "") $load_coverage_db(load);
    if (name != "") $set_coverage_db_name(name);
    if ($test$plusargs("first")) begin
      a1 = new; x = 0; a1.sample();
      a2 = new; x = 1; a2.sample();
    end else begin
      a2 = new;
      a1 = new;
    end
    $display("C %.2f %.2f", cg1::get_coverage(), cg2::get_coverage());
    $finish;
  end
endmodule"#;
    let first = run_source(&dir, src, &["-s", "top", "+first", "+name=one.db"]);
    assert!(first.contains("C 25.00 50.00"), "{first}");
    let second = run_source(&dir, src, &["-s", "top", "+load=one.db", "+name=two.db"]);
    assert!(
        !second.contains("$load_coverage_db: cannot load"),
        "§19.9: saved rows must survive reverse construction order: {second}"
    );
    assert!(
        second.contains("C 25.00 50.00"),
        "each covergroup type must keep its own imported bins: {second}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
