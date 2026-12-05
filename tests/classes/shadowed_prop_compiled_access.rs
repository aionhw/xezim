//! D.5: a bare shadowed INTEGRAL property read/write inside a method of its
//! declaring (lexical) class must compile to a runtime-resolved
//! `LoadClassMember` / `StoreClassMember` instead of a per-statement AST
//! fallback. The runtime applies the interpreter's `shadowed_prop_key_in`
//! rule (§8.14): a `base` method reads/writes the copy `base` DECLARES even
//! when the receiver is a subclass that re-declares the same name. This is
//! byte-for-byte identical to the AST interpreter (and the reference
//! simulators) across the tier boundary.
//!
//! Before the fix, every bare shadowed property access in a compiled method
//! bailed to the AST interpreter (`method_class_shadow`), once per executed
//! statement — the dominant remaining D.5 hot-path cost (600k fallbacks /
//! ~12 s on a hot shadowed-property loop).

use std::path::PathBuf;
use std::process::Command;

fn xezim_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_xezim"))
}

/// Run the source through `xezim`, forcing either a pure-AST "OFF" run
/// (tier 10^6: a body never compiles) or an eager "ON" run (tier 0: compile
/// the admitted method on its first call). Both must produce identical
/// output; the ON run must actually admit the method body (a positive VM
/// method profile).
fn run_mode(source: &str, name: &str, tier: &str) -> (String, String) {
    let dir = std::env::temp_dir().join(format!(
        "xezim-shadowprop-{}-{}",
        std::process::id(),
        name
    ));
    std::fs::create_dir_all(&dir).expect("test dir");
    let src = dir.join("input.sv");
    let cache = dir.join("cache");
    std::fs::write(&src, source).unwrap();
    let output = Command::new("timeout")
        .args(["--kill-after=5s", "90s"])
        .arg(xezim_bin())
        .args(["--simulate", "-s", "top"])
        .arg(&src)
        .env("XEZIM_COMPILE_METHODS", "1")
        .env("XEZIM_METHOD_TIER", tier)
        .env("XEZIM_METHOD_PROFILE", "1")
        .env("XEZIM_METHOD_CACHE", &cache)
        .output()
        .expect("shadow-prop subprocess");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("T|"))
        .collect::<Vec<_>>()
        .join("\n");
    // Count admitted compiled blocks in the persisted method cache.
    let mut blocks = 0usize;
    if cache.exists() {
        for entry in std::fs::read_dir(&cache).unwrap() {
            let p = entry.unwrap().path();
            if p.extension().is_some_and(|e| e == "bin") {
                let outcome = xezim::compiler::bytecode::decode_persisted_method_outcome(
                    &std::fs::read(p).unwrap(),
                )
                .expect("valid method cache");
                if matches!(
                    outcome,
                    xezim::compiler::bytecode::PersistedMethodOutcome::Block { .. }
                ) {
                    blocks += 1;
                }
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
    (stdout, format!("blocks={blocks}"))
}

const SHADOWED_READ_SRC: &str = r#"
class base;
  int m_depth;
  function automatic void setv(); m_depth = 5; endfunction
  // A hot method that reads `bare` shadowed integral property `m_depth`.
  function automatic int get_depth();
    int s;
    s = 0;
    for (int i = 0; i < 100; i++) begin
      s = s + m_depth + i;
    end
    return s;
  endfunction
endclass

class derived extends base;
  int m_depth; // shadows base.m_depth
  function new();
    super.new();
    super.m_depth = 200;
    m_depth = 100;
  endfunction
endclass

module top;
  derived d;
  integer acc;
  integer i;
  initial begin
    acc = 0;
    d = new();
    for (i = 0; i < 3000; i++) begin
      acc = acc + d.get_depth();
    end
    $display("T|VALUE acc=%0d", acc);
    $finish;
  end
endmodule
"#;

// Per-call s = sum_{i<100}(200 + i) = 24950; 3000 calls -> 74850000.
const SHADOWED_READ_EXPECTED: &str = "T|VALUE acc=74850000";

#[test]
fn shadowed_bare_read_is_byte_identical_to_ast() {
    if !super::compiled_method_test_env::policies(&[("1", "1000000"), ("1", "0")]) {
        return;
    }
    let (ast, astb) = run_mode(SHADOWED_READ_SRC, "readoff", "1000000");
    assert!(
        ast.contains(SHADOWED_READ_EXPECTED),
        "gate-off output wrong:\n{}",
        ast
    );
    let (comp, compb) = run_mode(SHADOWED_READ_SRC, "readon", "0");
    assert!(
        comp.contains(SHADOWED_READ_EXPECTED),
        "compiled output wrong:\n{}",
        comp
    );
    assert_eq!(
        &ast, &comp,
        "compiled shadowed-property read diverged from AST\n--- ON ---\n{}\n--- OFF ---\n{}",
        comp, ast
    );
    assert!(
        compb != "blocks=0",
        "compiled run admitted no method block: {}",
        compb
    );
    // The AST run must have admitted nothing (pure interpreter control).
    assert_eq!(
        astb, "blocks=0",
        "gate-off run unexpectedly compiled a block: {}",
        astb
    );
}

const SHADOWED_WRITE_SRC: &str = r#"
class base;
  int m_cnt;
  function automatic void bump();
    m_cnt = m_cnt + 1; // bare shadowed integral property STORE
  endfunction
  function automatic int get_base_cnt();
    return m_cnt; // resolves lexically to base::m_cnt
  endfunction
endclass

class derived extends base;
  int m_cnt; // shadows base.m_cnt
  function new();
    super.new();
    super.m_cnt = 10;
    m_cnt = 1000;
  endfunction
  function automatic int get_derived_cnt();
    return m_cnt; // resolves lexically to derived::m_cnt
  endfunction
endclass

module top;
  derived d;
  integer i;
  initial begin
    d = new();
    for (i = 0; i < 250; i = i + 1) begin
      d.bump(); // hot; base.bump writes base::m_cnt, never derived::m_cnt
    end
    $display("T|VALUE base_cnt=%0d derived_cnt=%0d", d.get_base_cnt(), d.get_derived_cnt());
    $finish;
  end
endmodule
"#;

// base::m_cnt starts at 10 and 250 bumps -> 260. derived::m_cnt stays 1000.
const SHADOWED_WRITE_EXPECTED: &str = "T|VALUE base_cnt=260 derived_cnt=1000";

#[test]
fn shadowed_bare_store_targets_the_declared_copy() {
    if !super::compiled_method_test_env::policies(&[("1", "1000000"), ("1", "0")]) {
        return;
    }
    let (ast, _) = run_mode(SHADOWED_WRITE_SRC, "writeoff", "1000000");
    assert!(
        ast.contains(SHADOWED_WRITE_EXPECTED),
        "gate-off output wrong:\n{}",
        ast
    );
    let (comp, compb) = run_mode(SHADOWED_WRITE_SRC, "writeon", "0");
    assert!(
        comp.contains(SHADOWED_WRITE_EXPECTED),
        "compiled output wrong:\n{}",
        comp
    );
    assert_eq!(
        &ast, &comp,
        "compiled shadowed-property store diverged from AST\n--- ON ---\n{}\n--- OFF ---\n{}",
        comp, ast
    );
    assert!(
        compb != "blocks=0",
        "compiled run admitted no method block: {}",
        compb
    );
}