//! §16.9.2, A.2.10: `sequence_expr ::= expression_or_dist [boolean_abbrev]`.
//! An unparenthesized repetition (`[*n]`, `[=n]`, `[->n]`, `[+]`) applies to
//! the whole expression before it, so `a == b [*2]` is `(a == b) [*2]`; it
//! was parsed as `a == (b [*2])`, the repetition marker inside the
//! comparison was an unknown system task worth 0, and the antecedent became
//! `a == 0`. `p ##1 q [*2]` still repeats `q` alone, and `x [+]` parses. The
//! conditional, implication and equivalence operators bind tighter than every
//! sequence operator, and a `dist` operand is checked as `inside` (§16.14.2).
//! Every failure and cover time below is the reference simulator's.

use std::path::PathBuf;
use std::process::Command;

fn run(name: &str, src: &str) -> String {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("sva_repetition_precedence_1692");
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join(format!("{name}.sv"));
    std::fs::write(&sv, src).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "t", "--no-cache", sv.to_str().unwrap()])
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "run failed:\n{text}");
    assert!(!text.contains("unknown system task"), "{text}");
    text
}

/// The `FAIL`/`COVER` times reported for `label`, in order.
fn times(text: &str, label: &str) -> Vec<u64> {
    let mut times: Vec<u64> = text
        .lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            let kind = words.next()?;
            if (kind == "FAIL" || kind == "COVER") && words.next()? == label {
                words.next()?.parse().ok()
            } else {
                None
            }
        })
        .collect();
    times.sort_unstable();
    times
}

fn check(text: &str, expected: &[(&str, &str)]) {
    for (label, want) in expected {
        let want: Vec<u64> = want
            .split_whitespace()
            .map(|t| t.parse().unwrap())
            .collect();
        assert_eq!(times(text, label), want, "{label}:\n{text}");
    }
}

#[test]
fn issue_example_passes_vacuously() {
    let text = run("issue", ISSUE);
    assert!(!text.contains("failed"), "{text}");
    assert!(text.contains("done"), "{text}");
}

#[test]
fn repetition_applies_to_the_whole_expression() {
    let text = run("grouping", GROUPING);
    check(
        &text,
        &[
            (
                "C1",
                "25 35 65 75 85 125 135 135 145 195 195 205 225 235 235",
            ),
            ("E1", "15 25 75 95 105 135"),
            ("E2", "25 75"),
            ("E3", "85"),
            ("E4", "175 235 235"),
            ("E5", "35 205"),
            ("E6", "175"),
            ("G1", "25 75 125 135 135 195 195 225"),
            ("L1", "15 55 65 125 195"),
            ("L2", "35 65 115 155 175 205"),
            ("N1", "45 75 135 215"),
            ("R1", "25 25 45 75 75 135 135 135 135 215 215 215"),
            ("R2", "195"),
            ("S1", "15 25 75 95 105 135"),
            ("T1", "15 125 185 195 225"),
            ("T2", "15 25 75 95 105 135 165"),
            ("T3", "15 25 75 95 105 135"),
        ],
    );
}

#[test]
fn dist_operand_is_checked_as_inside() {
    let text = run("dist", DIST);
    check(
        &text,
        &[
            ("D1", "5 25 25 45 45 65 85 85 105 105 125 125 145"),
            ("D2", "25 65 105 145"),
            ("D3", ""),
            ("D4", "45 45 125 125"),
            ("D5", "85"),
            ("D6", "55 75 135 155"),
        ],
    );
}

const ISSUE: &str = r#"module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic a = 0, b = 1, c = 0;  // a != b always, so the antecedent never matches
  assert property (@(posedge clk) a == b [*2] |-> c)
    else $error("A1 failed: a==b [*2] |-> c");
  assert property (@(posedge clk) (a == b) [*2] |-> c)
    else $error("A2 failed: (a==b) [*2] |-> c");
  assert property (@(posedge clk) a == b [->1] |-> c)
    else $error("A3 failed");
  assert property (@(posedge clk) a == b [=1] |-> c)
    else $error("A4 failed");
  initial begin
    #100;
    $display("done");
    $finish;
  end
endmodule
"#;

const GROUPING: &str = r#"module t;
  logic clk = 0;
  always #5 clk = ~clk;
  localparam logic [23:0] PA = 24'b0110_1110_0101_1100_0111_0011;
  localparam logic [23:0] PB = 24'b0100_1011_0101_0100_0110_0011;
  localparam logic [23:0] PC = 24'b1001_0010_1100_1001_0100_1000;
  localparam logic [23:0] PX = 24'b0011_1101_1001_1110_0110_1011;
  localparam logic [23:0] PY = 24'b1010_0100_0110_0001_1001_0100;
  int cyc = 0;
  logic a, b, c, x, y;
  assign a = PA[cyc];
  assign b = PB[cyc];
  assign c = PC[cyc];
  assign x = PX[cyc];
  assign y = PY[cyc];
  always @(negedge clk) if (cyc < 23) cyc <= cyc + 1;
  sequence s_eq2;
    a == b [*2];
  endsequence
  E1: assert property (@(posedge clk) a == b [*2] |-> c) else $display("FAIL E1 %0t", $time);
  E2: assert property (@(posedge clk) a && b [*2] |=> c) else $display("FAIL E2 %0t", $time);
  E3: assert property (@(posedge clk) !a [*2] |-> x) else $display("FAIL E3 %0t", $time);
  E4: assert property (@(posedge clk) a | b [*1:2] ##1 c |-> x) else $display("FAIL E4 %0t", $time);
  E5: assert property (@(posedge clk) x ##1 a == b [*2] |-> y) else $display("FAIL E5 %0t", $time);
  E6: assert property (@(posedge clk) x ##1 b [*2] |-> y) else $display("FAIL E6 %0t", $time);
  G1: assert property (@(posedge clk) x ##1 a == b [->2] |-> c) else $display("FAIL G1 %0t", $time);
  N1: assert property (@(posedge clk) x ##1 a == b [=2] ##1 y |-> c) else $display("FAIL N1 %0t", $time);
  R1: assert property (@(posedge clk) x [+] ##1 y |-> c) else $display("FAIL R1 %0t", $time);
  R2: assert property (@(posedge clk) a ##1 x && y [+] ##1 b |-> c) else $display("FAIL R2 %0t", $time);
  S1: assert property (@(posedge clk) s_eq2 |-> c) else $display("FAIL S1 %0t", $time);
  T1: assert property (@(posedge clk) x ? a : b [*2] |-> c) else $display("FAIL T1 %0t", $time);
  T2: assert property (@(posedge clk) a -> b [*2] |-> c) else $display("FAIL T2 %0t", $time);
  T3: assert property (@(posedge clk) a <-> b [*2] |-> c) else $display("FAIL T3 %0t", $time);
  L1: assert property (@(posedge clk) a ##1 x ? b : c |-> y) else $display("FAIL L1 %0t", $time);
  L2: assert property (@(posedge clk) a -> b ##1 c |-> y) else $display("FAIL L2 %0t", $time);
  C1: cover property (@(posedge clk) x ##1 a == b [->2]) $display("COVER C1 %0t", $time);
  initial begin
    #245;
    $finish;
  end
endmodule
"#;

const DIST: &str = r#"module t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [2:0] v = 0;
  logic a = 0;
  always @(negedge clk) begin v <= v + 3; a <= ~a; end
  sequence s1; v + 1 dist {[2:4] := 2, 7 :/ 1}; endsequence
  D1: assert property (@(posedge clk) a ##1 v dist {[1:3] := 1} ##1 a) else $display("FAIL D1 %0t", $time);
  D2: assert property (@(posedge clk) s1 |-> a) else $display("FAIL D2 %0t", $time);
  D3: assert property (@(posedge clk) (v dist {0, 6} [->1]) |=> a) else $display("FAIL D3 %0t", $time);
  D4: assert property (@(posedge clk) $past(v) dist {1 := 1, 6 := 1} [*1:2] |-> a) else $display("FAIL D4 %0t", $time);
  D5: assert property (@(posedge clk) v dist {3 := 1} or a ##1 !a |-> v != 0) else $display("FAIL D5 %0t", $time);
  D6: assert property (@(posedge clk) a |-> v ^ 3'b001 dist {[0:3] :/ 1}) else $display("FAIL D6 %0t", $time);
  initial begin
    #165;
    $finish;
  end
endmodule
"#;
