//! §6.21 / §10.5: class static property initializers that reference runtime
//! state (a package/module STATIC VARIABLE whose value the elaborator cannot
//! const-fold) must be seeded once at time 0 AFTER the package/module
//! non-constant declaration initializers run. Before the fix:
//!  - package `static int p2 = p1 + 5;` was const-folded at elaboration (p1
//!    read as its default 0) instead of evaluated as a runtime blocking-assign
//!    in declaration order, so `p2` got 5 not 15;
//!  - a class static `static int sc = pk::p2 + 1;` was seeded lazily on first
//!    read, re-evaluating against a later-mutated package var.
//!
//! Expected lines come from both the reference simulator and xcelium
//! (byte-for-byte identical). CONSTANT class statics (`'1`, string literals)
//! stay on the elaborator's const-folded default — eagerly re-seeding them
//! corrupted a 1-bit fill value (`s8=1` instead of `ff`) or re-padded a string
//! out to the 1024-bit max string width.

const PFX: &str = "cspo";
use std::process::Command;

/// Run `src` with top `top` and return its `T|` lines.
fn run(tag: &str, src: &str, top: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_{}_{}_{}", PFX, tag, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join("t.sv");
    std::fs::write(&sv, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .arg("--simulate")
        .arg("-s")
        .arg(top)
        .arg(sv.to_str().unwrap())
        .output()
        .expect("failed to run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(|l| l.trim_end().to_string())
        .collect()
}

fn check(tag: &str, src: &str, top: &str, expected: &[&str]) {
    let got = run(tag, src, top);
    assert_eq!(
        got,
        expected.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        "T| lines differ from the reference"
    );
}

/// non-constant package decl inits evaluate in declaration order, and the
/// class static referencing them seeds after (sc = p2 + 1 = 16).
#[test]
fn class_static_after_package_decl_inits() {
    const SRC: &str = r#"
package pk;
  static int p1 = 10;
  static int p2 = p1 + 5;
endpackage
class C;
  static int sc = pk::p2 + 1;
endclass
module top;
  initial begin
    #1 $display("T| sc=%0d (p1=%0d p2=%0d)", C::sc, pk::p1, pk::p2);
    $finish;
  end
endmodule
"#;
    check("decl", SRC, "top", &["T| sc=16 (p1=10 p2=15)"]);
}

/// A class static is seeded once at time 0. Later mutation of the package var
/// must NOT re-seed it (the old lazy read re-evaluated and gave 1000).
#[test]
fn class_static_eager_at_time0_not_reevaluated() {
    const SRC: &str = r#"
package pk;
  static int p1 = 10;
  static int p2 = p1 + 5;
endpackage
class C;
  static int sc = pk::p2 + 1;
endclass
module top;
  int out;
  initial begin
    out = C::sc;        // force a read at time 0
    #1 pk::p2 = 999;    // mutate AFTER time 0; static already seeded
    #1 $display("T| sc=%0d (p2=%0d)", C::sc, pk::p2);
    $finish;
  end
endmodule
"#;
    check("eager", SRC, "top", &["T| sc=16 (p2=999)"]);
}

/// Package static decl-init ordering, standalone.
#[test]
fn package_static_decl_init_order() {
    const SRC: &str = r#"
package pk;
  static int p1 = 10;
  static int p2 = p1 + 5;
endpackage
module top;
  initial begin
    #1 $display("T| p1=%0d p2=%0d", pk::p1, pk::p2);
    $finish;
  end
endmodule
"#;
    check("pkg", SRC, "top", &["T| p1=10 p2=15"]);
}

/// CONSTANT plain statics keep the elaborator's const-folded default: `'1`
/// widens to the declared 8 bits (ff), not a 1-bit fill value (1), and a
/// string literal is not re-padded to the 1024-bit max string width.
#[test]
fn constant_class_statics_keep_const_folded_default() {
    const SRC: &str = r#"
class C;
  static bit [7:0] s8 = '1;
  static string nm = "q";
  static int zero = 0;
endclass
module top;
  initial begin
    $display("T| s8=%h nm=%s zero=%0d", C::s8, C::nm, C::zero);
    $finish;
  end
endmodule
"#;
    check("const", SRC, "top", &["T| s8=ff nm=q zero=0"]);
}