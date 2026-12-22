//! IEEE 1800-2023 §9.4.2.4 and §16.10: a sequence used as an event control
//! evaluates its local variables, one copy for each attempt. All attempts,
//! of every sequence with a variable of that name, shared one, and
//! initialisers did not run.

use xezim::simulate;

/// The `R` lines, sorted: the order of two events in one time slot is free.
fn lines(items: &str) -> Vec<String> {
    // `d` is sampled 0, 1, 2, 3 at 5, 15, 25, 35.
    let src = format!(
        r#"
module t;
  bit g = 0;
  int d = 0;
  always #5 g = ~g;
  always @(negedge g) d = d + 1;
  initial #42 $finish;
{items}
endmodule
"#
    );
    let result = simulate(&src, 100).expect("simulation failed");
    let warned = result.warned_system_task_names();
    assert!(warned.is_empty(), "{warned:?}");
    let mut lines: Vec<String> = result
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect();
    lines.sort();
    lines
}

#[test]
fn a_sequence_event_compares_with_the_value_its_attempt_stored() {
    let out = lines(
        r#"
  sequence same; int v; @(posedge g) (1, v = d) ##1 (d == v); endsequence
  sequence next; int v; @(posedge g) (1, v = d) ##1 (d == v + 1); endsequence
  // Two attempts are in flight at a time, each with its own `v`.
  sequence apart; int v; @(posedge g) (d < 2, v = d) ##2 (d == v + 2); endsequence
  always @(same) $display("R same %0t", $time);
  always @(next) $display("R next %0t", $time);
  always @(apart) $display("R apart %0t", $time);
"#,
    );
    assert_eq!(
        out,
        [
            "R apart 25",
            "R apart 35",
            "R next 15",
            "R next 25",
            "R next 35"
        ]
    );
}

#[test]
fn a_sequence_event_runs_the_initialisers_of_its_local_variables() {
    let out = lines(
        r#"
  sequence s; int v = d + 1; byte n = 2; @(posedge g) 1 ##1 (d == v && n == 2); endsequence
  sequence w; int v = d; @(posedge g) 1 ##1 (d == v); endsequence
  always @(s) $display("R init %0t", $time);
  always @(w) $display("R wrong %0t", $time);
"#,
    );
    assert_eq!(out, ["R init 15", "R init 25", "R init 35"]);
}

#[test]
fn a_property_with_a_local_variable_gives_no_warning() {
    let out = lines(
        r#"
  property p; int v; @(posedge g) (1, v = d) ##1 (d == v + 1); endproperty
  cover property (p) $display("R cover %0t", $time);
"#,
    );
    assert_eq!(out, ["R cover 15", "R cover 25", "R cover 35"]);
}
