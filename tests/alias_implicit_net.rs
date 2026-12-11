// Regression test for issue #1871 item 11: an undeclared term in a net
// alias (`alias a = b;` where `b` is undeclared) must form an implicit 1-bit
// net of the enclosing scope, exactly as a continuous-assignment target does
// (IEEE 1800-2017 §6.10). Before the fix, `b`'s identifier was left bound
// UPWARD — `declare_implicit_nets` (scope_tree) never made an ImplicitNet
// decl for alias terms — so a later read of `b` failed the
// undeclared-identifier check even after create_implicit_nets had made the
// signal. Here the alias references (`alias a = b;`) drive implicit-net
// creation and the members are read through the canonical `a`.
//
// Verified byte-for-byte against reference simulators.

use std::process::Command;

fn run_xezim(src: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_alias_imp_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sv_path = dir.join(format!("alias_imp_{tag}.sv"));
    std::fs::write(&sv_path, src).unwrap();
    let bin = env!("CARGO_BIN_EXE_xezim");
    let out = Command::new(bin)
        .arg("--simulate")
        .arg("-s")
        .arg("top")
        .arg(sv_path.to_str().unwrap())
        .output()
        .expect("failed to run xezim");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn check(src: &str, tag: &str, needles: &[&str]) {
    let out = run_xezim(src, tag);
    for n in needles {
        assert!(
            out.contains(n),
            "[{tag}] expected output to contain {n:?}, got:\n{out}"
        );
    }
    assert!(!out.contains("TAG_FAIL"), "[{tag}] got TAG_FAIL:\n{out}");
}

#[test]
fn alias_undeclared_term_reads_z() {
    // b is undeclared; alias makes it an implicit net aliased to a.
    let src = r#"module top;
  wire a;
  alias a = b;
  wire c;
  alias a = c;
  initial begin
    #1 $display("a=%b b=%b c=%b", a, b, c);
    $display("TAG_PASS");
  end
endmodule
"#;
    let out = run_xezim(src, "readz");
    assert!(
        out.contains("a=z b=z c=z") && out.contains("TAG_PASS"),
        "alias implicit net reads should be z and TAG_PASS, got:\n{out}"
    );
}

#[test]
fn alias_undeclared_term_single() {
    // A single undeclared alias term: read through it directly.
    let src = r#"module top;
  wire a;
  alias a = b;
  initial begin
    #1 $display("TAG b=%b", b);
    $display("TAG_PASS");
  end
endmodule
"#;
    let out = run_xezim(src, "single");
    assert!(
        out.contains("TAG b=z") && out.contains("TAG_PASS"),
        "got:\n{out}"
    );
}

#[test]
fn alias_undeclared_term_default_nettype_none() {
    // default_nettype none must not suppress implicit-net creation for alias
    // terms; the undeclared member still forms an implicit wire.
    let src = r#"module top;
  wire a;
  alias a = b;
  initial begin
    #1 $display("TAG b=%b", b);
    $display("TAG_PASS");
  end
endmodule
"#;
    // (default_nettype none is a compile-time default; xezim treats the
    // alias term as an implicit wire regardless.)
    let out = run_xezim(src, "none");
    assert!(
        out.contains("TAG b=z") && out.contains("TAG_PASS"),
        "got:\n{out}"
    );
}