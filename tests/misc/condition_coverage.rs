//! Condition coverage (`--code-coverage=condition`): the true/false outcome of
//! each atomic boolean guard in `if` / `else if`, `while`, `do while`, `for`
//! and `?:`, reported in the `conditions[]` array of xezim_cov.json.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_cond_cov_{}_{}", tag, std::process::id()));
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

fn results(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("cov.json")).unwrap_or_default()
}

fn extract<'a>(row: &'a str, key: &str) -> &'a str {
    let i = row.find(key).unwrap() + key.len();
    let rest = &row[i..];
    let j = rest
        .find(|c: char| c == ',' || c == '}')
        .unwrap_or(rest.len());
    rest[..j].trim_matches('"')
}

/// Every `conditions[]` row of `kind`, in source order as the compiler lists
/// them: `(true_count, false_count)`.
fn cond_rows(json: &str, kind: &str) -> Vec<(u64, u64)> {
    let Some(start) = json.find("\"conditions\": [") else {
        panic!("no conditions array: {json}");
    };
    let block = &json[start + "\"conditions\": [".len()..];
    let end = block.find(']').unwrap();
    let block = &block[..end];
    let mut rows = Vec::new();
    for row in block.split("}, {") {
        let row = row.trim_start_matches('{').trim_end_matches('}');
        if extract(row, "\"kind\": \"") == kind {
            let t: u64 = extract(row, "\"true\": ").parse().unwrap();
            let f: u64 = extract(row, "\"false\": ").parse().unwrap();
            rows.push((t, f));
        }
    }
    rows
}

fn one_row(json: &str, kind: &str) -> (u64, u64) {
    let rows = cond_rows(json, kind);
    assert_eq!(rows.len(), 1, "kind {kind}: {json}");
    rows[0]
}

/// A bare boolean identifier guard: true on the first pass, false on the
/// second, so both outcomes count once.
#[test]
fn bare_identifier_if() {
    let d = scratch("ident");
    let src = "\
module tb;
  logic en;
  int x;
  initial begin
    en = 1;
    if (en) x = 1; else x = 2;
    en = 0;
    if (en) x = 1; else x = 2;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(cond_rows(&json, "if"), vec![(1, 0), (0, 1)]);
}

/// A relational test counts true and false outcomes.
#[test]
fn relational_if() {
    let d = scratch("rel");
    let src = "\
module tb;
  int x, y;
  initial begin
    x = 3; y = 2;
    if (x > y) x = 1; else x = 0;
    x = 1; y = 4;
    if (x > y) x = 1; else x = 0;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(cond_rows(&json, "if"), vec![(1, 0), (0, 1)]);
}

/// `&&` splits into its operands: each operand owns a site. The left operand
/// went true then false; the right is only evaluated when the left holds.
#[test]
fn and_condition_splits() {
    let d = scratch("and");
    let src = "\
module tb;
  logic a, b;
  int x;
  initial begin
    a = 1; b = 1;
    if (a && b) x = 1; else x = 2;
    a = 0;
    if (a && b) x = 1; else x = 2;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    let rows = cond_rows(&json, "if");
    // Two `if` guards, each split into `a` then `b`: left operand first.
    let a: Vec<(u64, u64)> = rows.iter().copied().step_by(2).collect();
    let b: Vec<(u64, u64)> = rows.iter().copied().skip(1).step_by(2).collect();
    assert_eq!(a, [(1, 0), (0, 1)]);
    assert_eq!(b, [(1, 0), (0, 0)]);
}

/// `!` passes through to its operand; the negation itself owns no site.
#[test]
fn negation_passes_through() {
    let d = scratch("not");
    let src = "\
module tb;
  logic a;
  int x;
  initial begin
    a = 1;
    if (!a) x = 1; else x = 2;
    a = 0;
    if (!a) x = 1; else x = 2;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    // One operand site per guard; the site counts the operand `a`, not `!a`.
    assert_eq!(cond_rows(&json, "if"), vec![(1, 0), (0, 1)]);
}

#[test]
fn while_condition() {
    let d = scratch("while");
    let src = "\
module tb;
  int i;
  initial begin
    while (i < 3) i++;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(one_row(&json, "while"), (3, 1));
}

#[test]
fn do_while_condition() {
    let d = scratch("dowhile");
    let src = "\
module tb;
  int y;
  initial begin
    y = 2;
    do y = y - 1; while (y > 0);
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(one_row(&json, "do while"), (1, 1));
}

#[test]
fn for_condition() {
    let d = scratch("for");
    let src = "\
module tb;
  int i, c;
  initial begin
    for (i = 0; i < 2; i++) c = ~c;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(one_row(&json, "for"), (2, 1));
}

#[test]
fn ternary_condition() {
    let d = scratch("ternary");
    let src = "\
module tb;
  logic [1:0] sel;
  int x;
  initial begin
    sel = 0;
    x = (sel == 0) ? 1 : 2;
    sel = 1;
    x = (sel == 0) ? 1 : 2;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(cond_rows(&json, "ternary"), vec![(1, 0), (0, 1)]);
}

/// An x/z condition counts neither outcome.
#[test]
fn unknown_condition_counts_neither() {
    let d = scratch("xz");
    let src = "\
module tb;
  logic zcond;
  int x;
  initial begin
    zcond = 1'bx;
    if (zcond) x = 1; else x = 2;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(one_row(&json, "if"), (0, 0));
}

/// Condition-only collection writes no statement, branch or toggle arrays; a
/// run without condition coverage writes no `conditions` array.
#[test]
fn kind_isolation() {
    let d = scratch("isolate");
    let src = "\
module tb;
  logic a;
  int x;
  initial begin
    a = 1;
    if (a) x = 1; else x = 2;
    $finish;
  end
endmodule
";
    let on = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        on.status.success(),
        "{}",
        String::from_utf8_lossy(&on.stderr)
    );
    let json = results(&d);
    assert!(json.contains("\"kinds\": [\"condition\"]"), "{json}");
    assert!(!json.contains("\"statements\""), "{json}");
    assert!(!json.contains("\"branches\""), "{json}");
    assert!(!json.contains("\"toggles\""), "{json}");

    let off = run(&d, src, &["--code-coverage=branch"]);
    assert!(
        off.status.success(),
        "{}",
        String::from_utf8_lossy(&off.stderr)
    );
    let json = results(&d);
    assert!(!json.contains("\"conditions\""), "{json}");
}

/// An `inside` set membership test counts true and false outcomes.
#[test]
fn inside_condition() {
    let d = scratch("inside");
    let src = "\
module tb;
  int x;
  initial begin
    x = 2;
    if (x inside {1, 2, 4}) x = 1; else x = 0;
    x = 3;
    if (x inside {1, 2, 4}) x = 1; else x = 0;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(cond_rows(&json, "if"), vec![(1, 0), (0, 1)]);
}

/// `--code-coverage-scope` keeps the condition sites of the listed instance
/// subtree only; the top testbench's own guard produces no report rows.
#[test]
fn scope_filter_limits_condition_sites() {
    let d = scratch("scope");
    let src = "\
module child;
  int v;
  initial begin
    v = 1;
    if (v > 0) v = 2;
    $finish;
  end
endmodule
module tb;
  child u();
  logic a;
  initial begin
    a = 1;
    if (a) begin end
  end
endmodule
";
    let out = run(
        &d,
        src,
        &["--code-coverage=condition", "--code-coverage-scope=tb.u"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert!(json.contains("\"scope\": \"tb.u\""), "{json}");
    assert!(!json.contains("\"scope\": \"tb\""), "{json}");
}

/// The same design run twice reports identical counts.
#[test]
fn deterministic_across_runs() {
    let d = scratch("determinism");
    let src = "\
module tb;
  logic a, b;
  int x;
  initial begin
    a = 1; b = 1;
    if (a && b) x = 1; else x = 2;
    a = 0;
    if (a && b) x = 1; else x = 2;
    $finish;
  end
endmodule
";
    let first = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let json1 = results(&d);
    let second = run(&d, src, &["--code-coverage=condition"]);
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let json2 = results(&d);
    assert_eq!(json1, json2);
}

/// §12.6: adding condition probes preserves the match's then-branch binding.
#[test]
fn match_condition_keeps_the_pattern_binding() {
    let d = scratch("match_binding");
    let src = r#"
module top;
  typedef union tagged { void Empty; int Data; } item_t;
  item_t item;
  initial begin
    item = tagged Data (42);
    repeat (2) begin
      if (item matches tagged Data .n) $display("binding=%0d", n);
      else $display("miss");
      item = tagged Empty;
    end
    $finish;
  end
endmodule
"#;
    let out = run(&d, src, &["--code-coverage=condition,branch"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("binding=42") && text.contains("miss"), "{text}");
    assert_eq!(one_row(&results(&d), "if"), (1, 1));
}
