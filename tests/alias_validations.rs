// Regression tests for issue #1871 net-aliasing (IEEE 1800-2023 §10.11)
// VALIDATIONS and operand grammar:
//   * a single-operand `alias a ;` is rejected (needs `= b [...]`),
//   * aliasing a net to itself / repeating an operand is rejected,
//   * only nets may be aliased — a variable operand is rejected,
//   * members must be type-compatible (same declared net type: `wand = wor`
//     and even `wire = tri` are illegal),
//   * a valid multi-operand alias still unifies onto one storage.
// Verified against reference simulators.

use std::process::Command;

fn xezim_err(src: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_aliasv_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sv_path = dir.join(format!("alias_{tag}.sv"));
    std::fs::write(&sv_path, src).unwrap();
    let bin = env!("CARGO_BIN_EXE_xezim");
    let out = Command::new(bin)
        .arg("--simulate")
        .arg("-s")
        .arg("top")
        .arg(sv_path.to_str().unwrap())
        .output()
        .expect("failed to run xezim");
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    s
}

#[test]
fn single_operand_alias_rejected() {
    let out = xezim_err("module top; wire a; alias a; endmodule\n", "single");
    assert!(
        out.contains("at least two net operands"),
        "single-operand alias must be rejected, got:\n{out}"
    );
}

#[test]
fn self_alias_rejected() {
    let out = xezim_err("module top; wire a; alias a = a; endmodule\n", "self");
    assert!(
        out.contains("to itself"),
        "self-alias must be rejected, got:\n{out}"
    );
}

#[test]
fn variable_operand_rejected() {
    let out = xezim_err(
        "module top; wire a; reg b; alias a = b; endmodule\n",
        "var",
    );
    assert!(
        out.contains("only nets may be aliased"),
        "variable alias operand must be rejected, got:\n{out}"
    );
}

#[test]
fn mismatched_net_types_rejected() {
    for (net, tag) in [
        ("wand a; wor b;", "wandro"),
        ("wand a; wire b;", "wandwire"),
        ("tri a; wire b;", "triwire"),
        ("supply0 a; wire b;", "supply"),
    ] {
        let src = format!("module top; {net} alias a = b; endmodule\n");
        let out = xezim_err(&src, tag);
        assert!(
            out.contains("same net type"),
            "incompatible net-type alias {tag} must be rejected, got:\n{out}"
        );
    }
}

#[test]
fn compatible_net_types_accepted() {
    for (net, tag) in [
        ("wire a; wire b;", "wirewire"),
        ("wand a; wand b;", "wandwand"),
        ("tri a; tri b;", "tritri"),
    ] {
        let src = format!(
            "module top; {net} alias a = b; initial $display(\"TAG_LIVE\"); endmodule\n"
        );
        let out = xezim_err(&src, tag);
        assert!(
            out.contains("TAG_LIVE") && !out.contains("Simulation error"),
            "compatible net-type alias {tag} must be accepted, got:\n{out}"
        );
    }
}

#[test]
fn multi_operand_alias_shared_value() {
    // Two whole nets unified onto one storage: driving one shows on the other.
    let src = r#"module top;
  wire a, b, c;
  alias a = b = c;
  reg d = 1'b0;
  assign c = d;
  initial begin
    #1 d = 1'b1;
    #1 $display("t2 a=%b b=%b c=%b", a, b, c);
  end
endmodule
"#;
    let out = xezim_err(src, "multi");
    assert!(
        out.contains("t2 a=1 b=1 c=1"),
        "multi-operand alias must unify onto one value, got:\n{out}"
    );
}