//! IEEE 1800-2023 §16.9.2: an empty match next to a `##` delay. `empty ##n s`
//! is `##(n-1) s`, `s ##n empty` is `s ##(n-1) 1`, and `##0` beside an empty
//! match never matches. `a[*0] ##1 b` used to wait one cycle for `b`, as if it
//! were `##1 b`.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 200)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

/// Posedges at 5, 15, 25, ...; `b` is high at 5 and `c` at 15, `a` never.
const TB: &str = r#"
module t;
  bit clk = 0, a = 0, b = 0, c = 0;
  always #5 clk = ~clk;
  initial begin #2 b = 1; #10 b = 0; c = 1; #10 c = 0; end
  BODY
endmodule
"#;

fn run(body: &str) -> Vec<String> {
    lines(&TB.replace("BODY", body))
}

#[test]
fn a_leading_empty_repetition_drops_one_cycle_of_the_delay() {
    // `a[*0] ##1 b` is `b`: it matches at 5, where `b` holds.
    let out = run("cover property (@(posedge clk) a[*0] ##1 b) $display(\"R m t=%0t\", $time);");
    assert_eq!(out, ["R m t=5"]);
}

#[test]
fn an_inner_empty_repetition_joins_its_neighbours_one_cycle_apart() {
    // `b ##1 a[*0] ##1 c` is `b ##1 c`: `b` at 5, `c` at 15.
    let out = run("cover property (@(posedge clk) b ##1 a[*0] ##1 c) $display(\"R m t=%0t\", $time);");
    assert_eq!(out, ["R m t=15"]);
}

#[test]
fn a_trailing_empty_repetition_ends_with_the_sequence_before_it() {
    // `b ##1 a[*0]` is `b ##0 1`: it ends at 5, with `b`.
    let out = run("cover property (@(posedge clk) b ##1 a[*0]) $display(\"R m t=%0t\", $time);");
    assert_eq!(out, ["R m t=5"]);
}

#[test]
fn an_empty_repetition_fused_with_zero_delay_never_matches() {
    // `a[*0] ##0 b` has no match; `a[*0:1] ##0 b` only its `a ##0 b` one.
    let out = run(
        "cover property (@(posedge clk) a[*0] ##0 b) $display(\"R z t=%0t\", $time);\n\
         cover property (@(posedge clk) a[*0:1] ##0 b) $display(\"R y t=%0t\", $time);",
    );
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn an_optional_repetition_keeps_both_lengths() {
    // `b[*0:1] ##1 c`: the empty case is `c` (15), the one-cycle case
    // `b ##1 c` (attempt at 5, ending at 15).
    let out = run("cover property (@(posedge clk) b[*0:1] ##1 c) $display(\"R m t=%0t\", $time);");
    assert_eq!(out, ["R m t=15", "R m t=15"]);
}

#[test]
fn preceding_zero_delay_rejects_an_inner_empty_match() {
    let out = run(
        "cover property (@(posedge clk) b ##0 a[*0:1] ##1 b) $display(\"R bad t=%0t\", $time);\n\
         cover property (@(posedge clk) b ##[0:1] a[*0:1] ##1 c) $display(\"R ok t=%0t\", $time);",
    );
    assert_eq!(out, ["R ok t=15"]);
}
