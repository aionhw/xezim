//! #1873 Item 2 (Ch10 §10.6.1/§10.6.2): concatenation LHS on procedural
//! `assign`/`deassign` and `force`/`release`.
//!
//! A concatenation LHS is decomposed into per-member overrides: each member
//! drives its bit slice of the RHS (fitted to the concatenation's total
//! width, MSB-first) and is tracked independently, so changing the source
//! re-slices and re-drives every member, and `deassign`/`release` on the
//! concat releases every member. Nested concatenations drill down to leaf
//! signals. `force` sits above `assign` on the concat exactly as on a single
//! target: `force` supersedes, `assign` can't clobber an active `force`, and
//! `release` re-establishes a surviving procedural assign.
//!
//! Expected lines validated byte-for-byte against reference simulators.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "xezim_concat_lhs_tracking_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(tag: &str, src: &str) -> Vec<String> {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect()
}

#[test]
fn assign_concat_members_track_source_changes() {
    // `assign {a, b} = src` drives each member from its slice of the concat
    // source. src it 8 bits into a 16-bit concat: `a` (high byte) is the
    // zero-extension (00), `b` (low byte) tracks src. Loading a new src
    // re-slices and re-drives `b`.
    let src = r#"
module top;
  logic [7:0] a, b;
  logic [7:0] src = 8'h12;
  initial begin
    assign {a, b} = src;
    #1;
    $display("R| a=%h b=%h", a, b);
    src = 8'hAB;
    #1;
    $display("R| a=%h b=%h", a, b);
    deassign {a, b};
    $display("R| deassigned a=%h b=%h", a, b);
  end
endmodule
"#;
    let got = run("assign_concat", src);
    let want = vec![
        "a=00 b=12",
        "a=00 b=ab",
        "deassigned a=00 b=ab",
    ];
    assert_eq!(got, want, "{got:?}");
}

#[test]
fn force_concat_loaded_width_and_release_keeps_value() {
    // A 16-bit source maps MSB-first onto {a, b}; changing the source
    // re-drives both members while the force is active; releasing the concat
    // of undriven variables keeps their last forced value.
    let src = r#"
module top;
  logic [7:0] a, b;
  logic [15:0] src = 16'h1234;
  initial begin
    force {a, b} = src;
    #1;
    $display("R| a=%h b=%h", a, b);
    src = 16'hABCD;
    #1;
    $display("R| a=%h b=%h", a, b);
    release {a, b};
    $display("R| released a=%h b=%h", a, b);
  end
endmodule
"#;
    let got = run("force_concat", src);
    let want = vec![
        "a=12 b=34",
        "a=ab b=cd",
        "released a=ab b=cd",
    ];
    assert_eq!(got, want, "{got:?}");
}

#[test]
fn concat_assign_force_two_layer_release_reestablishes() {
    // The two independent override layers hold on a concat: an active force
    // supersedes the procedural assign (which keeps re-evaluating underneath),
    // and `release` re-establishes the surviving assign's current value.
    let src = r#"
module top;
  logic [7:0] a, b;
  logic [15:0] src = 16'h2222;
  initial begin
    assign {a, b} = src;
    #1;
    force {a, b} = 16'hCF74;
    #1;
    src = 16'h9999;
    #1;
    $display("R| forced a=%h b=%h", a, b);
    release {a, b};
    #1;
    $display("R| released a=%h b=%h", a, b);
  end
endmodule
"#;
    let got = run("concat_two_layer", src);
    let want = vec!["forced a=cf b=74", "released a=99 b=99"];
    assert_eq!(got, want, "{got:?}");
}

#[test]
fn nested_concat_members_reach_leaf_signals() {
    // Nested concatenations drill down to leaf signals so each is sliced and
    // driven individually within the outer concat's bit range.
    let src = r#"
module top;
  logic [7:0] a, b, c;
  logic [3:0] lo;
  initial begin
    assign {a, lo, {b, c}} = 32'h12345678;
    #1;
    $display("R| a=%h lo=%h b=%h c=%h", a, lo, b, c);
    deassign {a, lo, {b, c}};
  end
endmodule
"#;
    let got = run("nested_concat", src);
    let want = vec!["a=23 lo=4 b=56 c=78"];
    assert_eq!(got, want, "{got:?}");
}