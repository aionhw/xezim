//! Expression coverage (`--code-coverage=expression`): the true/false outcome
//! of boolean subexpressions used outside control-flow guards, reported in
//! the `expressions[]` array of xezim_cov.json.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_expr_cov_{}_{}", tag, std::process::id()));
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

/// Every `expressions[]` row of `kind`, in source order as the compiler lists
/// them: `(true_count, false_count)`.
fn expr_rows(json: &str, kind: &str) -> Vec<(u64, u64)> {
    let Some(start) = json.find("\"expressions\": [") else {
        panic!("no expressions array: {json}");
    };
    let block = &json[start + "\"expressions\": [".len()..];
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

/// A relational expression assigned to a variable records both outcomes.
#[test]
fn relational_assignment() {
    let d = scratch("rel");
    let src = "\
module tb;
  int x, y;
  bit z;
  initial begin
    x = 3; y = 2;
    z = x > y;
    x = 1; y = 4;
    z = x > y;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=expression"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(expr_rows(&json, "assign"), vec![(1, 0), (0, 1)]);
}

/// A compound logical expression records its compound nodes and atomic leaves.
#[test]
fn logical_assignment_splits() {
    let d = scratch("logical");
    let src = "\
module tb;
  bit a, b, c, d, y;
  initial begin
    a = 1; b = 1; c = 0; d = 0;
    y = (a && b) || (c && d);
    a = 0; b = 1; c = 1; d = 0;
    y = (a && b) || (c && d);
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=expression"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    // Compiler order: the outer `||`, left operands and left `&&`, then right
    // operands and right `&&`; the second assignment repeats the same sites.
    assert_eq!(
        expr_rows(&json, "assign"),
        vec![(1, 0), (1, 0), (0, 0), (0, 0), (0, 1), (0, 0), (1, 0), (0, 1)]
    );
    assert_eq!(
        expr_rows(&json, "logical"),
        vec![(1, 0), (1, 0), (0, 0), (0, 1), (0, 1), (0, 1)]
    );
}

/// Continuous assignments use the same expression sites as procedural assigns.
#[test]
fn continuous_assignment() {
    let d = scratch("assign");
    let src = "\
module tb;
  wire y;
  bit a, b;
  assign y = a || b;
  initial begin
    a = 1; b = 0;
    #1;
    a = 0; b = 0;
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=expression"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(expr_rows(&json, "assign"), vec![(1, 1), (0, 2)]);
    assert_eq!(expr_rows(&json, "logical"), vec![(1, 1)]);
}

/// A function `return` expression owns a `return` site.
#[test]
fn return_expression() {
    let d = scratch("return");
    let src = "\
module tb;
  bit a, b;
  function automatic bit eq(bit x, bit y);
    return x == y;
  endfunction
  initial begin
    a = 1; b = 1;
    void'(eq(a, b));
    a = 0; b = 1;
    void'(eq(a, b));
    $finish;
  end
endmodule
";
    let out = run(&d, src, &["--code-coverage=expression"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = results(&d);
    assert_eq!(expr_rows(&json, "return"), vec![(1, 1)]);
}

/// Without expression coverage the results file writes no `expressions` array.
#[test]
fn omitted_when_disabled() {
    let on = scratch("on");
    let off = scratch("off");
    let src = "\
module tb;
  bit a, b, y;
  initial begin
    y = a && b;
    $finish;
  end
endmodule
";
    let on_out = run(&on, src, &["--code-coverage=expression"]);
    assert!(on_out.status.success());
    let off_out = run(&off, src, &["--code-coverage=branch"]);
    assert!(off_out.status.success());
    assert!(results(&on).contains("\"expressions\""));
    assert!(!results(&off).contains("\"expressions\""));
}

/// §7.6. An ordinary assignment can copy a whole collection.
#[test]
fn coverage_preserves_whole_collection_copies() {
    let src = r#"
module tb;
  int a[2], b[2], q[$], dest[$];
  initial begin
    a[0] = 42; a[1] = 55; b = a;
    q.push_back(91); dest = q;
    $display("copy %0d %0d %0d %0d", b[0], b[1], dest.size(), dest[0]);
    $finish;
  end
endmodule
"#;
    for (tag, args) in [
        ("plain", &[][..]),
        ("expr", &["--code-coverage=expression"][..]),
        ("all", &["--code-coverage=all"][..]),
    ] {
        let out = run(&scratch(tag), src, args);
        assert!(out.status.success(), "{tag}: {out:?}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("copy 42 55 1 91"), "{tag}: {stdout}");
    }
}
