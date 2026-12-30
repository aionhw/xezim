//! The §40.3.2 coverage system tasks/functions: `$coverage_get`,
//! `$coverage_get_max`, `$coverage_control`, `$coverage_save`,
//! `$set_coverage_db_name`, plus the `$coverage_merge` / `$load_coverage_db`
//! native database operations.
//!
//! Coverage configuration and the database path are process-wide. Keep these
//! tests in their own binary and hold the lock across each entire scenario.
use std::fs;
use std::sync::Mutex;

use xezim::compiler::simulator::{
    CodeCoverage, KIND_STATEMENT, KIND_TOGGLE, set_code_coverage, set_coverage_db_path,
};

static COVERAGE: Mutex<()> = Mutex::new(());

fn int(sim: &xezim::compiler::Simulator, name: &str) -> i64 {
    sim.get_signal(name)
        .unwrap_or_else(|| panic!("signal not found: {name}"))
        .to_i64()
        .unwrap_or_else(|| panic!("{name} not i64-able"))
}

#[test]
fn coverage_queries_control_save_and_merge() {
    let _guard = COVERAGE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("xezim_cov_sys_tasks_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("coverage output directory");
    let default_db = dir.join("default.json");
    let renamed_db = dir.join("other.json");

    set_code_coverage(Some(CodeCoverage {
        kinds: KIND_STATEMENT | KIND_TOGGLE,
        scopes: Vec::new(),
    }));
    set_coverage_db_path(default_db.clone());

    let renamed = renamed_db.display().to_string();
    let src = format!(
        r#"
module tb;
  integer g_stmt, m_stmt, g_tog, m_tog;
  integer c_start, c_reset, c_stop, c_check, c_bad_cmd, c_bad_type;
  integer merge_res, load_res;
  logic clk = 0;
  logic [1:0] v;
  always #5 clk = ~clk;
  initial begin
    v = 2'd0;
    #1 v = 2'd1;
    #1 v = 2'd2;
    // §40.3.2.2/.3: covered count and total, global aggregate.
    g_stmt = $coverage_get(22, "", "");
    m_stmt = $coverage_get_max(22, "", "");
    g_tog  = $coverage_get(23, "", "");
    m_tog  = $coverage_get_max(23, "", "");
    // §40.3.2.6: START / RESET / STOP / CHECK, plus unknown command/type.
    c_start    = $coverage_control(0, 22, "", "");
    c_reset    = $coverage_control(2, 22, "", "");
    c_stop     = $coverage_control(1, 22, "", "");
    c_check    = $coverage_control(3, 22, "", "");
    c_bad_cmd  = $coverage_control(9, 22, "", "");
    c_bad_type = $coverage_control(0, 77, "", "");
    // Invalid empty input paths.
    merge_res = $coverage_merge(22, "");
    load_res  = $load_coverage_db("");
    // Redirect the save target; an empty save name keeps that path.
    $set_coverage_db_name("{renamed}");
    $coverage_save(22, "");
    #20 $finish;
  end
endmodule
"#
    );
    let sim = xezim::simulate(&src, 200).expect("simulate failed");

    // Covered <= total for statement and toggle; totals are non-empty.
    assert!(
        int(&sim, "g_stmt") <= int(&sim, "m_stmt"),
        "stmt: {:?}",
        int(&sim, "m_stmt")
    );
    assert!(int(&sim, "m_stmt") > 0, "statement total must be collected");
    assert!(
        int(&sim, "g_tog") <= int(&sim, "m_tog"),
        "toggle: {:?}",
        int(&sim, "m_tog")
    );
    assert!(int(&sim, "m_tog") > 0, "toggle total must be collected");

    // Status constants: START/RESET/STOP -> OK (1); CHECK after STOP -> NOCOV (0);
    // unknown command or unknown type -> ERROR (-1).
    assert_eq!(int(&sim, "c_start"), 1, "START status");
    assert_eq!(int(&sim, "c_reset"), 1, "RESET status");
    assert_eq!(int(&sim, "c_stop"), 1, "STOP status");
    assert_eq!(int(&sim, "c_check"), 0, "CHECK while stopped");
    assert_eq!(int(&sim, "c_bad_cmd"), -1, "unknown command status");
    assert_eq!(int(&sim, "c_bad_type"), -1, "unknown type status");

    // Empty input paths report ERROR and warn once.
    assert_eq!(int(&sim, "merge_res"), -1, "invalid merge path");
    assert_eq!(int(&sim, "load_res"), -1, "invalid load path");
    let warned = sim.warned_system_task_names();
    assert!(
        warned.contains(&"$coverage_merge".to_string()),
        "{warned:?}"
    );
    assert!(
        warned.contains(&"$load_coverage_db".to_string()),
        "{warned:?}"
    );
    for handled in [
        "$coverage_control",
        "$coverage_get",
        "$coverage_get_max",
        "$coverage_save",
        "$set_coverage_db_name",
    ] {
        assert!(
            !warned.contains(&handled.to_string()),
            "{handled} must not warn: {warned:?}"
        );
    }

    // $set_coverage_db_name redirected the save: the renamed database exists.
    assert!(renamed_db.exists(), "renamed coverage DB must be written");

    // --- RESET clears assertion coverage counters for type SV_COV_ASSERTION ---
    let assert_db = dir.join("assert.json");
    set_code_coverage(Some(CodeCoverage {
        kinds: KIND_STATEMENT | KIND_TOGGLE,
        scopes: Vec::new(),
    }));
    set_coverage_db_path(assert_db.clone());
    let assert_src = r#"
module tb;
  integer g_pre, g_post, c_reset;
  initial begin
    assert (1 == 1);
    assert (2 > 1);
    g_pre = $coverage_get(20, "", "");
    c_reset = $coverage_control(2, 20, "", "");
    g_post = $coverage_get(20, "", "");
    $finish;
  end
endmodule
"#;
    let assert_sim = xezim::simulate(assert_src, 100).expect("assertion reset simulate failed");
    assert!(
        int(&assert_sim, "g_pre") > 0,
        "assertion sites covered before reset: {}",
        int(&assert_sim, "g_pre")
    );
    assert_eq!(int(&assert_sim, "c_reset"), 1, "assertion RESET status");
    assert_eq!(
        int(&assert_sim, "g_post"),
        0,
        "assertion covered count after reset"
    );

    // --- START after STOP resyncs the toggle baseline: the transition made
    //     while stopped must not be credited as a rise after resumption. ---
    let toggle_db = dir.join("toggle.json");
    set_code_coverage(Some(CodeCoverage {
        kinds: KIND_TOGGLE,
        scopes: Vec::new(),
    }));
    set_coverage_db_path(toggle_db.clone());
    let toggle_src = r#"
module tb;
  logic t = 1'b0;
  initial begin
    $coverage_control(1, 23, "", "");  // STOP
    t = 1'b1;                          // changed while collection was stopped
    $coverage_control(0, 23, "", "");  // START: resync baseline to current
    #10 $finish;
  end
endmodule
"#;
    let _toggle_sim = xezim::simulate(toggle_src, 100).expect("toggle resync simulate failed");
    let json = fs::read_to_string(&toggle_db).expect("toggle coverage DB written");
    let root: serde_json::Value = serde_json::from_str(&json).expect("coverage JSON");
    let rise = root["code_coverage"]["scopes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|scope| scope["toggles"].as_array())
        .flatten()
        .find(|row| row["signal"].as_str() == Some("t"))
        .and_then(|row| row["rise"].as_array())
        .and_then(|rise| rise.first())
        .and_then(|v| v.as_u64());
    assert_eq!(
        rise,
        Some(0),
        "no rise credited for the transition made while stopped: {json}"
    );

    // §40.3.2: module selection sums both instances. A reset on one instance
    // must not affect its sibling or other kinds in the selected scope.
    let saved = dir.join("saved.json");
    let end = dir.join("end.json");
    set_coverage_db_path(end.clone());
    set_code_coverage(Some(CodeCoverage {
        kinds: KIND_STATEMENT | KIND_TOGGLE,
        scopes: Vec::new(),
    }));
    let scoped = r#"
module leaf;
  bit v;
  initial begin
    #1 v = 1;
    assert(v);
    #4 v = 0;
  end
endmodule
module tb;
  leaf a();
  leaf b();
  integer all_max, one_max, a_before, b_before, a_after, b_after, restored;
  integer saved, merged, stopped, partial, other_type, tog_before, tog_after;
  integer max_early, max_late, a_assert, b_assert, bad, wrong_type, corrupt, loaded;
  bit p;
  covergroup cg;
    cp: coverpoint p;
  endgroup
  cg g;
  initial begin
    g = new();
    max_early = $coverage_get_max(20,11,$root);
    g.sample();
    #2;
    all_max = $coverage_get_max(22,10,"leaf");
    one_max = $coverage_get_max(22,10,tb.a);
    a_before = $coverage_get(22,11,tb.a);
    b_before = $coverage_get(22,11,tb.b);
    tog_before = $coverage_get(23,11,tb.a);
    saved = $coverage_save(22,"SAVED");
    $coverage_control(2,22,11,tb.a);
    a_after = $coverage_get(22,11,tb.a);
    b_after = $coverage_get(22,11,tb.b);
    tog_after = $coverage_get(23,11,tb.a);
    $coverage_control(2,20,11,tb.a);
    max_late = $coverage_get_max(20,11,$root);
    a_assert = $coverage_get(20,11,tb.a);
    b_assert = $coverage_get(20,11,tb.b);
    merged = $coverage_merge(22,"SAVED");
    wrong_type = $coverage_merge(23,"SAVED");
    restored = $coverage_get(22,11,tb.a);
    $coverage_control(1,22,11,tb.a);
    stopped = $coverage_control(3,22,11,tb.a);
    partial = $coverage_control(3,22,10,"leaf");
    other_type = $coverage_control(3,23,11,tb.a);
    bad = $coverage_get(22,99,"leaf");
    corrupt = $coverage_merge(22,"BAD");
    loaded = $load_coverage_db("END");
    #5 $finish;
  end
endmodule
"#
    .replace("SAVED", saved.to_str().unwrap())
    .replace("BAD", dir.join("bad.json").to_str().unwrap())
    .replace("END", end.to_str().unwrap());
    fs::write(dir.join("bad.json"), "{}").unwrap();
    let _ = fs::remove_file(&end);
    for expected_load in [-1, 1] {
        let s = xezim::simulate(&scoped, 100).expect("scoped coverage");
        for (name, want) in [
            ("saved", 1),
            ("merged", 1),
            ("wrong_type", 0),
            ("a_after", 0),
            ("stopped", 0),
            ("partial", 2),
            ("other_type", 1),
            ("bad", -1),
            ("corrupt", -1),
            ("max_early", 2),
            ("max_late", 2),
            ("a_assert", 0),
            ("b_assert", 1),
            ("loaded", expected_load),
        ] {
            assert_eq!(int(&s, name), want, "{name}");
        }
        assert!(int(&s, "a_before") > 0);
        assert!(int(&s, "tog_before") > 0);
        assert_eq!(int(&s, "all_max"), 2 * int(&s, "one_max"));
        assert_eq!(int(&s, "a_before"), int(&s, "restored"));
        assert_eq!(int(&s, "b_before"), int(&s, "b_after"));
        assert_eq!(int(&s, "tog_before"), int(&s, "tog_after"));
    }
    let json: serde_json::Value = serde_json::from_slice(&fs::read(end).unwrap()).unwrap();
    assert_eq!(json["xezim_counts"]["groups"][0]["samples"], 2);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn successive_library_simulations_write_distinct_coverage_databases() {
    let _guard = COVERAGE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("xezim_coverage_path_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("coverage output directory");
    let first = dir.join("first.json");
    let second = dir.join("second.json");
    set_code_coverage(Some(CodeCoverage {
        kinds: KIND_STATEMENT,
        scopes: Vec::new(),
    }));
    set_coverage_db_path(first.clone());
    xezim::simulate("module top; initial #1 $finish; endmodule", 20).expect("first run");
    let original = fs::read_to_string(&first).expect("first coverage database");

    set_coverage_db_path(second.clone());
    xezim::simulate("module top; initial #7 $finish; endmodule", 20).expect("second run");
    let later = fs::read_to_string(&second).expect("second coverage database");
    let retained = fs::read_to_string(&first).expect("first database still exists");
    fs::remove_dir_all(dir).expect("remove test output");
    assert_eq!(original, retained);
    assert_ne!(original, later);
}

mod declaration_and_selects;
