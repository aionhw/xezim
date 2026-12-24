//! FSM coverage (`--code-coverage=fsm`): the states a state machine's state
//! variable can take and the transitions the source declares between them,
//! reported in the `fsms[]` array of xezim_cov.json.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_fsm_cov_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Run xezim on `src` (written to `t.sv` in `dir`) with `args`; the results
/// file is `cov.json` there.
fn run(dir: &Path, src: &str, args: &[&str]) -> Output {
    std::fs::write(dir.join("t.sv"), src).unwrap();
    Command::new(xezim())
        .current_dir(dir)
        .env("XEZIM_COV_DB", dir.join("cov.json"))
        .env_remove("XEZIM_CODE_COVERAGE")
        .env_remove("XEZIM_VERBOSE")
        .args(args)
        .arg("t.sv")
        .output()
        .expect("run xezim")
}

fn coverage(dir: &Path) -> Value {
    let text = std::fs::read_to_string(dir.join("cov.json")).expect("cov.json");
    let doc: Value = serde_json::from_str(&text).expect("cov.json parses");
    doc["code_coverage"].clone()
}

/// The one machine of the top scope, as `(states, transitions)` of `fsms[0]`.
fn fsm_of(cov: &Value) -> &Value {
    let scopes = cov["scopes"].as_array().expect("scopes");
    let top = scopes
        .iter()
        .find(|s| s["scope"] == "top")
        .unwrap_or_else(|| panic!("no top scope: {cov}"));
    let fsms = top["fsms"].as_array().unwrap_or_else(|| panic!("no fsms: {top}"));
    assert_eq!(fsms.len(), 1, "one machine: {fsms:?}");
    &fsms[0]
}

/// `(name, value, count)` of every state, in value order.
fn states(fsm: &Value) -> Vec<(String, u64, u64)> {
    fsm["states"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["state"].as_str().unwrap().to_string(),
                s["value"].as_u64().unwrap(),
                s["count"].as_u64().unwrap(),
            )
        })
        .collect()
}

/// `(from, to, count)` of every declared transition, in source order.
fn transitions(fsm: &Value) -> Vec<(String, String, u64)> {
    fsm["transitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["from"].as_str().unwrap().to_string(),
                t["to"].as_str().unwrap().to_string(),
                t["count"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn pair(from: &str, to: &str, count: u64) -> (String, String, u64) {
    (from.to_string(), to.to_string(), count)
}

fn state(name: &str, value: u64, count: u64) -> (String, u64, u64) {
    (name.to_string(), value, count)
}

/// A two-process enum machine: the next-state `case` declares the transitions,
/// the clocked block writes the state, and both states and transitions are
/// counted where they are entered.
#[test]
fn two_process_enum() {
    let d = scratch("two_proc");
    let src = "\
module top;
  typedef enum logic [1:0] {IDLE, RUN, DONE} st_t;
  st_t state, next;
  logic clk = 0, rst = 1;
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
    #2 rst = 0;
    repeat (6) @(posedge clk);
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--simulate", "-s", "top", "--code-coverage=fsm"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let cov = coverage(&d);
    let fsm = fsm_of(&cov);
    assert_eq!(fsm["fsm"], "state");
    // t=1 resets into IDLE (from X: no arc), then IDLE->RUN->DONE->IDLE->RUN->
    // DONE->IDLE over the six posedges after reset.
    assert_eq!(
        states(fsm),
        vec![state("IDLE", 0, 3), state("RUN", 1, 2), state("DONE", 2, 2)]
    );
    assert_eq!(
        transitions(fsm),
        vec![
            pair("IDLE", "RUN", 2),
            pair("RUN", "DONE", 2),
            pair("DONE", "IDLE", 2),
        ]
    );
    assert_eq!(cov["fsm_state"]["covered"], 3);
    assert_eq!(cov["fsm_state"]["total"], 3);
    assert_eq!(cov["fsm_transition"]["covered"], 3);
    assert_eq!(cov["fsm_transition"]["total"], 3);
}

/// A one-process machine over `localparam`-named integer states: the states
/// come from the case labels and the assigned constants, and the `default`
/// arm declares no transition of its own.
#[test]
fn one_process_integer() {
    let d = scratch("one_proc");
    let src = "\
module top;
  localparam S0 = 3'd0, S1 = 3'd1, S2 = 3'd2;
  logic [2:0] state;
  logic clk = 0, rst = 1;
  always #1 clk = ~clk;
  always_ff @(posedge clk) begin
    if (rst) state <= S0;
    else begin
      case (state)
        S0: state <= S1;
        S1: state <= S2;
        S2: state <= S0;
        default: state <= S0;
      endcase
    end
  end
  initial begin
    #2 rst = 0;
    repeat (5) @(posedge clk);
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--simulate", "-s", "top", "--code-coverage=fsm"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let cov = coverage(&d);
    let fsm = fsm_of(&cov);
    assert_eq!(fsm["width"], 3);
    assert_eq!(
        states(fsm),
        vec![state("S0", 0, 2), state("S1", 1, 2), state("S2", 2, 2)]
    );
    // No declared S0->S0 arc, even though the reset and `default` arms assign
    // S0: a value is a state, not an arc.
    assert_eq!(
        transitions(fsm),
        vec![
            pair("S0", "S1", 2),
            pair("S1", "S2", 2),
            pair("S2", "S0", 1),
        ]
    );
}

/// A state and a transition the run never takes are reported uncovered: the
/// declared set is the source's, not the run's.
#[test]
fn unreached_state_and_transition() {
    let d = scratch("unreached");
    let src = "\
module top;
  typedef enum logic [1:0] {IDLE, BUSY, DONE, ERR} st_t;
  st_t state, next;
  logic clk = 0, rst = 1;
  always #1 clk = ~clk;
  always_comb begin
    case (state)
      IDLE: next = BUSY;
      BUSY: next = DONE;
      DONE: next = IDLE;
      default: next = IDLE;
    endcase
  end
  always_ff @(posedge clk)
    if (rst) state <= IDLE;
    else state <= next;
  initial begin
    #2 rst = 0;
    repeat (2) @(posedge clk);
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--simulate", "-s", "top", "--code-coverage=fsm"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let cov = coverage(&d);
    let fsm = fsm_of(&cov);
    // ERR is an enum member no branch assigns: declared, hence uncovered.
    assert_eq!(
        states(fsm),
        vec![
            state("IDLE", 0, 1),
            state("BUSY", 1, 1),
            state("DONE", 2, 1),
            state("ERR", 3, 0),
        ]
    );
    // DONE->IDLE is declared by the source but the run stops in DONE.
    assert_eq!(
        transitions(fsm),
        vec![
            pair("IDLE", "BUSY", 1),
            pair("BUSY", "DONE", 1),
            pair("DONE", "IDLE", 0),
        ]
    );
    assert_eq!(cov["fsm_state"]["covered"], 3);
    assert_eq!(cov["fsm_state"]["total"], 4);
    assert_eq!(cov["fsm_state"]["percent"], 75.0);
    assert_eq!(cov["fsm_transition"]["covered"], 2);
    assert_eq!(cov["fsm_transition"]["total"], 3);
}

/// A counter clocked by the same edge is not a state machine: its constant is
/// one state with no way in or out, so nothing is reported for it.
#[test]
fn counter_is_not_a_machine() {
    let d = scratch("counter");
    let src = "\
module top;
  logic [7:0] cnt;
  logic clk = 0, rst = 1;
  always #1 clk = ~clk;
  always_ff @(posedge clk)
    if (rst) cnt <= 8'd0;
    else cnt <= cnt + 8'd1;
  initial begin
    #2 rst = 0;
    repeat (3) @(posedge clk);
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--simulate", "-s", "top", "--code-coverage=fsm"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let cov = coverage(&d);
    for scope in cov["scopes"].as_array().unwrap() {
        assert_eq!(scope["fsms"].as_array().unwrap().len(), 0, "no machine: {scope}");
    }
    assert_eq!(cov["fsm_state"]["total"], 0);
}

/// `fsm_state` alone reports the states and no transitions; asking for no FSM
/// kind at all reports no `fsms` member.
#[test]
fn kinds_select_what_is_reported() {
    let d = scratch("kinds");
    let src = "\
module top;
  typedef enum logic {A, B} st_t;
  st_t state, next;
  logic clk = 0;
  always #1 clk = ~clk;
  always_comb next = (state == A) ? B : A;
  always_ff @(posedge clk) state <= next;
  initial begin
    repeat (3) @(posedge clk);
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--simulate", "-s", "top", "--code-coverage=fsm_state"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let cov = coverage(&d);
    let fsm = fsm_of(&cov);
    assert!(fsm.get("transitions").is_none(), "no transitions: {fsm}");
    assert_eq!(states(fsm).len(), 2usize);

    let out = run(&d, src, &["--simulate", "-s", "top", "--code-coverage=stmt"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let cov = coverage(&d);
    assert!(cov.get("fsm_state").is_none(), "no fsm tallies: {cov}");
    for scope in cov["scopes"].as_array().unwrap() {
        assert!(scope.get("fsms").is_none(), "no fsms: {scope}");
    }
}

/// `+cover=f` and `-coverage F` collect FSM coverage like the flag does.
#[test]
fn plusargs_collect_fsm() {
    let d = scratch("plusargs");
    let src = "\
module top;
  typedef enum logic {A, B} st_t;
  st_t state, next;
  logic clk = 0;
  always #1 clk = ~clk;
  always_comb next = (state == A) ? B : A;
  always_ff @(posedge clk) state <= next;
  initial begin
    repeat (3) @(posedge clk);
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--simulate", "-s", "top", "+cover=f"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains("no FSM"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cov = coverage(&d);
    assert_eq!(states(fsm_of(&cov)).len(), 2);

    let out = run(&d, src, &["--simulate", "-s", "top", "-coverage", "F"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let cov = coverage(&d);
    assert_eq!(states(fsm_of(&cov)).len(), 2);
}

/// A machine under an instance reports in that instance's scope, and the
/// design unit adds the instance's machine once.
#[test]
fn instance_scope() {
    let d = scratch("inst");
    let src = "\
module ctrl(input logic clk, rst);
  typedef enum logic [1:0] {A, B, C} st_t;
  st_t state, next;
  always_comb begin
    case (state)
      A: next = B;
      B: next = C;
      default: next = A;
    endcase
  end
  always_ff @(posedge clk)
    if (rst) state <= A;
    else state <= next;
endmodule

module top;
  logic clk = 0, rst = 1;
  always #1 clk = ~clk;
  ctrl u0(.clk(clk), .rst(rst));
  initial begin
    #2 rst = 0;
    repeat (4) @(posedge clk);
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--simulate", "-s", "top", "--code-coverage=fsm"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let cov = coverage(&d);
    let scopes = cov["scopes"].as_array().unwrap();
    let u0 = scopes
        .iter()
        .find(|s| s["scope"] == "top.u0")
        .unwrap_or_else(|| panic!("no top.u0 scope: {scopes:?}"));
    let fsm = &u0["fsms"].as_array().unwrap()[0];
    // Reset enters A at t=1; A->B at t=3 and again at t=9, B->C at t=5, and
    // the `default` arm's C->A declares no arc.
    assert_eq!(
        transitions(fsm),
        vec![pair("A", "B", 2), pair("B", "C", 1)]
    );
    assert_eq!(cov["fsm_transition"]["covered"], 2);
    assert_eq!(cov["fsm_transition"]["total"], 2);
}

/// §10.4.2 and §13.4. Coverage must preserve the number of function calls.
#[test]
fn fsm_assignment_calls_function_once() {
    let d = scratch("rhs_once");
    let src = r#"
module top;
  typedef enum logic {IDLE, RUN} state_t;
  state_t state;
  bit clk;
  int calls;
  function automatic state_t advance();
    calls++;
    return calls == 1 ? RUN : IDLE;
  endfunction
  always #1 clk = ~clk;
  always @(posedge clk)
    case (state)
      IDLE: state <= advance();
      RUN: state <= IDLE;
      default: state <= IDLE;
    endcase
  initial begin
    #4 $display("calls=%0d state=%b", calls, state);
    $finish;
  end
endmodule
"#;
    for kind in ["fsm", "all"] {
        let flag = format!("--code-coverage={kind}");
        for rhs in ["advance()", "advance", "(advance)"] {
            let src = src.replace("<= advance()", &format!("<= {rhs}"));
            let out = run(&d, &src, &["--simulate", "-s", "top", &flag]);
            assert!(out.status.success(), "{out:?}");
            assert!(String::from_utf8_lossy(&out.stdout).contains("calls=1 state=1"), "{out:?}");
            assert_eq!(states(fsm_of(&coverage(&d))).len(), 2);
        }
    }
    let _ = std::fs::remove_dir_all(d);
}
