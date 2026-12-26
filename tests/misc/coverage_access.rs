//! IEEE 1800-2023 §40.3 coverage access functions: `$coverage_control`,
//! `$coverage_get_max`, `$coverage_get`, `$coverage_save` and
//! `$coverage_merge`.
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_cov_access_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The lines `src` prints that start with `C `, without the `C `.
fn run(dir: &Path, src: &str, args: &[&str]) -> Vec<String> {
    std::fs::write(dir.join("t.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(dir)
        .env("XEZIM_COV_DB", dir.join("cov.json"))
        .env_remove("XEZIM_CODE_COVERAGE")
        .args(["-s", "tb"])
        .args(args)
        .arg("t.sv")
        .output()
        .expect("run xezim");
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("C ").map(str::to_string))
        .collect();
    assert!(
        !lines.is_empty(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    lines
}

fn run_once(tag: &str, src: &str, args: &[&str]) -> Vec<String> {
    let dir = scratch(tag);
    let lines = run(&dir, src, args);
    let _ = std::fs::remove_dir_all(dir);
    lines
}

/// `leaf` has two statements, of which `go` selects one; `mid` has none.
/// The inputs are variables, so no branch is folded away.
const TREE: &str = "\
module leaf(input logic go);
  int a, b;
  initial begin #1; if (go) a = 1; else b = 1; end
endmodule
module mid(input logic go); leaf l(go); endmodule
module tb;
  logic lo = 0, hi = 1;
  mid m0(lo);
  mid m1(hi);
  leaf l2(hi);
  initial begin
    #5;
";

#[test]
fn a_query_selects_instances_by_definition_or_by_path() {
    let src = format!(
        "{TREE}
    $display(\"C %0d\", $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_MODULE, l2));
    $display(\"C %0d\", $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_MODULE, \"leaf\")
                        / $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_MODULE, l2));
    $display(\"C %0d\", $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_MODULE, m0));
    $display(\"C %0d\", $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_HIER, m0)
                        == $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_MODULE, m0.l));
    $display(\"C %0d\", $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_HIER, \"mid\")
                        == 2 * $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_MODULE, $root.tb.m1.l));
    $display(\"C %0d\", $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_HIER, $root)
                        == $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_HIER, tb));
    $display(\"C %0d\", $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_MODULE, l2)
                        - $coverage_get(`SV_COV_STATEMENT, `SV_COV_MODULE, l2));
    $display(\"C %0d\", $coverage_get_max(`SV_COV_STATEMENT, `SV_COV_MODULE, \"nothing\"));
    $display(\"C %0d\", $coverage_get_max(99, `SV_COV_MODULE, l2));
    $display(\"C %0d\", $coverage_get_max(`SV_COV_STATEMENT, 99, l2));
    $finish;
  end
endmodule"
    );
    // The statements of `leaf`, as statement coverage counts them: the
    // delay and the two arms of the `if`.
    let want = ["3", "3", "0", "1", "1", "1", "1", "-1", "-1", "-1"];
    assert_eq!(
        run_once("select", &src, &["--code-coverage=statement"]),
        want
    );
}

#[test]
fn check_and_start_report_what_the_run_collects() {
    let src = format!(
        "{TREE}
    $display(\"C %0d\", $coverage_control(`SV_COV_CHECK, `SV_COV_STATEMENT, `SV_COV_HIER, $root));
    $display(\"C %0d\", $coverage_control(`SV_COV_START, `SV_COV_STATEMENT, `SV_COV_MODULE, l2));
    $display(\"C %0d\", $coverage_control(`SV_COV_CHECK, `SV_COV_TOGGLE, `SV_COV_HIER, $root));
    $display(\"C %0d\", $coverage_control(`SV_COV_CHECK, `SV_COV_FSM_STATE, `SV_COV_HIER, $root));
    $display(\"C %0d\", $coverage_control(9, `SV_COV_STATEMENT, `SV_COV_HIER, $root));
    $finish;
  end
endmodule"
    );
    let all = run_once("check_all", &src, &["--code-coverage=statement"]);
    assert_eq!(all, ["1", "1", "0", "0", "-1"]);
    let some = run_once(
        "check_some",
        &src,
        &["--code-coverage=statement", "--code-coverage-scope", "tb.m0"],
    );
    assert_eq!(some, ["2", "0", "0", "0", "-1"]);
    let none = run_once("check_none", &src, &[]);
    assert_eq!(none, ["0", "0", "0", "0", "-1"]);
}

/// §40.3.2.1, Table 40-2: a start over a hierarchy that is only partly
/// collected reports `SV_COV_PARTIAL`; one within the collected part
/// reports `SV_COV_OK`.
#[test]
fn a_start_over_a_partly_collected_hierarchy_is_partial() {
    let src = format!(
        "{TREE}
    $display(\"C %0d\", $coverage_control(`SV_COV_START, `SV_COV_STATEMENT, `SV_COV_HIER, tb));
    $display(\"C %0d\", $coverage_control(`SV_COV_START, `SV_COV_STATEMENT, `SV_COV_HIER, $root));
    $display(\"C %0d\", $coverage_control(`SV_COV_START, `SV_COV_STATEMENT, `SV_COV_HIER, m0));
    $display(\"C %0d\", $coverage_control(`SV_COV_START, `SV_COV_STATEMENT, `SV_COV_MODULE, l2));
    $finish;
  end
endmodule"
    );
    let all = run_once("start_all", &src, &["--code-coverage=statement"]);
    assert_eq!(all, ["1", "1", "1", "1"]);
    let some = run_once(
        "start_some",
        &src,
        &[
            "--code-coverage=statement",
            "--code-coverage-scope",
            "tb.m0",
        ],
    );
    assert_eq!(some, ["2", "2", "1", "0"]);
}

#[test]
fn stop_start_and_reset_change_what_counts() {
    let src = "\
module bitcell(input logic d);
  logic q;
  assign q = d;
endmodule
module tb;
  logic d0 = 0, d1 = 0;
  bitcell c0(d0);
  bitcell c1(d1);
  function void show(string when_);
    $display(\"C %s %0d %0d\", when_,
      $coverage_get(`SV_COV_TOGGLE, `SV_COV_MODULE, c0),
      $coverage_get(`SV_COV_TOGGLE, `SV_COV_MODULE, c1));
  endfunction
  initial begin
    #5 show(\"idle\");
    void'($coverage_control(`SV_COV_STOP, `SV_COV_TOGGLE, `SV_COV_MODULE, c0));
    d0 = 1; d1 = 1;
    #5 show(\"stopped\");
    void'($coverage_control(`SV_COV_START, `SV_COV_TOGGLE, `SV_COV_MODULE, \"bitcell\"));
    #5 show(\"started\");
    d0 = 0;
    #5 show(\"toggled\");
    void'($coverage_control(`SV_COV_RESET, `SV_COV_TOGGLE, `SV_COV_MODULE, c1));
    #5 show(\"reset\");
    $finish;
  end
endmodule";
    let want = [
        "idle 0 0",
        "stopped 0 2",
        "started 0 2",
        "toggled 2 2",
        "reset 2 0",
    ];
    assert_eq!(run_once("control", src, &["--code-coverage=toggle"]), want);
}

#[test]
fn an_assertion_is_covered_in_the_instance_it_passed_in() {
    let src = "\
module dut(input logic clk, input logic en);
  ap: assert property (@(posedge clk) en |-> 1'b1);
  cp: cover property (@(posedge clk) en);
  for (genvar i = 0; i < 2; i++) begin : g
    always @(posedge clk) if (en && i == 0) ai: assert (1);
  end
  always @(posedge clk) if (en) ad: assert #0 (1);
endmodule
module tb;
  logic clk = 0;
  dut on(clk, 1'b1);
  dut off(clk, 1'b0);
  initial begin
    repeat (4) #5 clk = ~clk;
    #1;
    $display(\"C %0d %0d\", $coverage_get_max(`SV_COV_ASSERTION, `SV_COV_MODULE, on),
      $coverage_get_max(`SV_COV_ASSERTION, `SV_COV_MODULE, \"dut\"));
    $display(\"C %0d %0d\", $coverage_get(`SV_COV_ASSERTION, `SV_COV_MODULE, on),
      $coverage_get(`SV_COV_ASSERTION, `SV_COV_MODULE, off));
    $display(\"C %0d\", $coverage_control(`SV_COV_CHECK, `SV_COV_ASSERTION, `SV_COV_HIER, $root));
    void'($coverage_control(`SV_COV_RESET, `SV_COV_ASSERTION, `SV_COV_HIER, $root));
    $display(\"C %0d\", $coverage_get(`SV_COV_ASSERTION, `SV_COV_HIER, $root));
    $finish;
  end
endmodule";
    assert_eq!(
        run_once("assertion", src, &[]),
        ["5 10", "4 0", "1", "0"]
    );
}

#[test]
fn saved_coverage_merges_into_a_later_run_of_the_design() {
    let dir = scratch("merge");
    let src = "\
module tb;
  int a, b, r;
  bit second;
  initial begin
    second = $test$plusargs(\"second\");
    #1;
    if (second) a = 1; else b = 1;
    #1;
    r = $coverage_get(`SV_COV_STATEMENT, `SV_COV_MODULE, tb);
    if (second) begin
      $display(\"C %0d\", $coverage_merge(`SV_COV_STATEMENT, \"first\"));
      $display(\"C %0d\", $coverage_get(`SV_COV_STATEMENT, `SV_COV_MODULE, tb) > r);
      $display(\"C %0d\", $coverage_merge(`SV_COV_TOGGLE, \"first\"));
      $display(\"C %0d\", $coverage_merge(`SV_COV_STATEMENT, \"missing\"));
    end else begin
      $display(\"C %0d\", $coverage_save(`SV_COV_STATEMENT, \"first\"));
      $display(\"C %0d\", $coverage_save(`SV_COV_TOGGLE, \"first\"));
    end
    $finish;
  end
endmodule";
    let cov = ["--code-coverage=statement"];
    assert_eq!(run(&dir, src, &cov), ["1", "0"]);
    assert_eq!(
        run(&dir, src, &["--code-coverage=statement", "+second"]),
        ["1", "1", "0", "-1"]
    );
    // Coverage of another design is an error (§40.3.2.4).
    let other = src.replace("int a, b, r;", "int a, b, r, other;");
    assert_eq!(
        run(&dir, &other, &["--code-coverage=statement", "+second"])[0],
        "-1"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// §40.3: FSM state coverage counts the states of the machines that
/// `--code-coverage=fsm` finds: `IDLE`, `RUN` and `DONE`, of which the run
/// reaches two.
#[test]
fn fsm_state_coverage_counts_the_states_reached() {
    let src = "\
module m(input logic clk, input logic go);
  typedef enum logic [1:0] {IDLE, RUN, DONE} st_t;
  st_t st;
  initial st = IDLE;
  always @(posedge clk)
    case (st)
      IDLE: if (go) st <= RUN;
      RUN: st <= IDLE;
      DONE: st <= IDLE;
    endcase
endmodule
module tb;
  logic clk = 0, go = 1;
  m u(clk, go);
  initial begin
    #1 clk = 1; #1 clk = 0; #1 clk = 1; #1 clk = 0;
    $display(\"C %0d\", $coverage_control(`SV_COV_CHECK, `SV_COV_FSM_STATE, `SV_COV_HIER, $root));
    $display(\"C %0d\", $coverage_get_max(`SV_COV_FSM_STATE, `SV_COV_MODULE, u));
    $display(\"C %0d\", $coverage_get(`SV_COV_FSM_STATE, `SV_COV_MODULE, u));
    $finish;
  end
endmodule";
    assert_eq!(run_once("fsm", src, &["--code-coverage=fsm"]), ["1", "3", "2"]);
}
