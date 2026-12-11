// Regression tests for issue #1871 §21.2.1.5 `%v` strength display on net
// bits: the strength abbreviation + logic value for each drive strength
// class (supply, strong, pull, weak, highz), both from a declared net
// drive strength and from an explicit continuous-assign strength. A `z`
// value displays as HiZ regardless of its configured strength.
// Verified byte-for-byte against reference simulators.

use std::process::Command;

fn xezim(src: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_strenv_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sv_path = dir.join(format!("stren_{tag}.sv"));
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
fn declared_and_explicit_strengths_match_reference() {
    let src = r#"module top;
  wire a;
  wire (weak0, weak1) wz = 1'b1;
  wire (supply0, highz1) hz = 1'b0;
  wire (pull0, strong1) ps = 1'b1;
  wire und;
  assign a = 1'b1;
  assign (pull1, pull0) und = 1'b0;
  initial begin
    #1 $display("T a=%v", a);
    #1 $display("T wz=%v", wz);
    #1 $display("T hz=%v", hz);
    #1 $display("T ps=%v", ps);
    #1 $display("T und=%v", und);
  end
endmodule
"#;
    let out = xezim(src, "all");
    for (line, want) in [
        ("a=", "T a=St1"),
        ("wz=", "T wz=We1"),
        ("hz=", "T hz=Su0"),
        ("ps=", "T ps=St1"),
        ("und=", "T und=Pu0"),
    ] {
        assert!(
            out.lines().any(|l| l.trim_end() == want && l.contains(line)),
            "expected {want} for {line}, got:\n{out}"
        );
    }
}

#[test]
fn highz_value_displays_hiz_regardless_of_strength() {
    // An undriven tri net reads z and must display as HiZ.
    let src = r#"module top;
  tri t;
  initial begin
    #1 $display("T t=%v", t);
    #1 $display("T tq=%b", t);
  end
endmodule
"#;
    let out = xezim(src, "z");
    assert!(
        out.lines().any(|l| l.trim_end().contains("T t=HiZ")),
        "undriven tri must display HiZ, got:\n{out}"
    );
    assert!(
        out.lines().any(|l| l.trim_end().contains("T tq=z")),
        "undriven tri value must be z, got:\n{out}"
    );
}

#[test]
fn multi_driver_conflict_resolves_strongest() {
    // Equal-strength conflicting drivers resolve to x and display StX; a
    // strong driver wins over a pull driver and keeps its value.
    let src = r#"module top;
  wire c1, c2;
  assign c1 = 1'b1;
  assign c1 = 1'b0;
  assign (pull1, pull0) c2 = 1'b1;
  assign (strong1, strong0) c2 = 1'b0;
  initial begin
    #1 $display("T c1=%b %v", c1, c1);
    #1 $display("T c2=%b %v", c2, c2);
  end
endmodule
"#;
    let out = xezim(src, "conflict");
    assert!(
        out.lines().any(|l| l.trim_end().contains("T c1=x StX")),
        "equal-strength conflict must be x / StX, got:\n{out}"
    );
    assert!(
        out.lines().any(|l| l.trim_end().contains("T c2=0 St0")),
        "strong driver must win over pull (+ weak), got:\n{out}"
    );
}

#[test]
fn aliased_member_reports_group_strength() {
    // §10.11: every member of an alias group names ONE net, so %v on a
    // non-canonical member must report the group's continuous-assign drive
    // strength (stored under the canonical), not fall back to a "strong"
    // reading. Byte-for-byte vs reference simulators.
    let src = r#"module top;
  wire a, b, c;
  alias a = b = c;
  assign (pull1, strong0) a = 1'b1;
  initial begin
    #1 $display("T a=%v b=%v c=%v", a, b, c);
  end
endmodule
"#;
    let out = xezim(src, "alias");
    assert!(
        out.lines().any(|l| l.trim_end().contains("T a=Pu1 b=Pu1 c=Pu1")),
        "every aliased member must %v as Pu1 (group pull/strong drive), got:\n{out}"
    );
}