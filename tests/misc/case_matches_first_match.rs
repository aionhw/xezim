//! §12.6.1: a plain or priority `case ... matches` stops at the first item
//! whose pattern and guard pass; guards on later items must not run. A
//! `unique` case still inspects every alternative to detect overlap.

use xezim::simulate;

fn source(qualifier: &str) -> String {
    format!(
        r#"
module top;
  typedef union tagged {{ int A; int B; }} u_t;
  u_t v;
  int f_n = 0, g_n = 0, a = 0;

  function automatic bit f(int x);
    f_n++;
    return 1;
  endfunction

  function automatic bit g(int x);
    g_n++;
    return 1;
  endfunction

  initial begin
    v = tagged A 5;
    {qualifier}case (v) matches
      tagged A .n &&& f(n): a = 1;
      tagged A .n &&& g(n): a = 2;
      default: a = 3;
    endcase
    $display("T|f=%0d g=%0d a=%0d", f_n, g_n, a);
  end
endmodule
"#
    )
}

fn first_line(qualifier: &str) -> String {
    let lines: Vec<String> = simulate(&source(qualifier), 100)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect();
    assert_eq!(lines.len(), 1);
    lines.into_iter().next().unwrap()
}

#[test]
fn plain_case_matches_stops_after_first_passing_item() {
    assert_eq!(first_line(""), "T|f=1 g=0 a=1");
}

#[test]
fn priority_case_matches_stops_after_first_passing_item() {
    assert_eq!(first_line("priority "), "T|f=1 g=0 a=1");
}

#[test]
fn unique_case_matches_scans_all_items_for_overlap() {
    assert_eq!(first_line("unique "), "T|f=1 g=1 a=1");
}

/// §12.6.1: distinguish early success from a missing priority match.
#[test]
fn priority_without_default_reports_only_a_miss() {
    sv_parser::set_sv2023(true);
    let hit = source("priority ").replace("default: a = 3;", "");
    let miss = hit.replace("tagged A 5", "tagged B 5");
    for (src, expected) in [(hit, false), (miss, true)] {
        let sim = simulate(&src, 100).expect("simulate");
        assert_eq!(sim.output.iter().any(|l| l.message.contains("no item matches")), expected);
    }
}
