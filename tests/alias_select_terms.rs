// Regression tests for issue #1871 §10.11 constant-select and
// concatenation alias terms (bit-overlay aliasing).
//
// The reference simulators ACCEPT `alias a[0] = b;`, `alias a[1:0] = b;`
// and `alias {a[1:0], a[3:2]} = {b, c};`, overlaying the selected bit
// ranges onto one shared physical wire (driving a member drives the shared
// wire, and every member observes it). xezim implements this as an
// elaboration rewrite: participating nets are partitioned into per-bit
// cells, aliased bits are fused onto one canonical wire, and each member
// net is reassembled from its cells so all reads and writes agree.

use std::process::Command;

fn run(src: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_alias_sel_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sv_path = dir.join(format!("alsel_{tag}.sv"));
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

fn fail(expect: &str, actual: &str) {
    // Simulation error must carry a diagnostic runtime "end" marker, never
    // just a value line; the sim ends with an error text regardless.
    panic!("expected a simulation error containing {expect:?}, got\n{actual}");
}

#[test]
fn bit_select_alias_overlays() {
    // Driving the unary member propagates to the shared wire and back.
    let out = run(
        "module top;
           wire [3:0] a; wire b;
           alias a[0] = b;
           assign a[0] = 1'b1;
           initial begin #1; $display(\"RES a=%b b=%b\", a, b); end
         endmodule\n",
        "bit",
    );
    assert!(
        out.contains("RES a=zzz1 b=1"),
        "drive a[0] must be seen on b as well, got:\n{out}"
    );
}

#[test]
fn part_select_alias_overlays() {
    // Part-selected member; driving the other member drives the wire.
    let out = run(
        "module top;
           wire [3:0] a; wire [1:0] b;
           alias a[1:0] = b;
           assign b = 2'b10;
           initial begin #1; $display(\"RES a=%b b=%b\", a, b); end
         endmodule\n",
        "part",
    );
    assert!(
        out.contains("RES a=zz10 b=10"),
        "drive b must propagate to a[1:0], got:\n{out}"
    );
}

#[test]
fn concat_alias_overlays() {
    let out = run(
        "module top;
           wire [3:0] a; wire [1:0] b, c;
           alias {a[1:0], a[3:2]} = {b, c};
           assign b = 2'b10; assign c = 2'b01;
           initial begin #1; $display(\"RES a=%b b=%b c=%b\", a, b, c); end
         endmodule\n",
        "cc",
    );
    assert!(
        out.contains("RES a=0110 b=10 c=01"),
        "concat alias must reassemble a=0110, got:\n{out}"
    );
}

#[test]
fn overlapping_cumulative_aliases_overlay() {
    let out = run(
        "module top;
           wire [3:0] a; wire [1:0] x, y;
           alias a[1:0] = x;
           alias a[3:2] = y;
           assign x = 2'b10; assign y = 2'b01;
           initial begin #1; $display(\"RES a=%b x=%b y=%b\", a, x, y); end
         endmodule\n",
        "overlap",
    );
    assert!(
        out.contains("RES a=0110 x=10 y=01"),
        "overlapping cumulative aliases must compose, got:\n{out}"
    );
}

#[test]
fn net_multi_driver_resolves_through_wire() {
    let out = run(
        "module top;
           wire [3:0] a; wire [1:0] b;
           alias a[1:0] = b;
           assign a[1:0] = 2'b10;
           assign b = 2'b00;
           initial begin #1; $display(\"RES a=%b b=%b\", a, b); end
         endmodule\n",
        "mdrv",
    );
    assert!(
        out.contains("RES a=zzx0 b=x0"),
        "competing drivers must resolve through the shared wire, got:\n{out}"
    );
}

#[test]
fn self_alias_rejected() {
    let out = run(
        "module top; wire [3:0] a; alias a[1:0] = a[1:0]; endmodule\n",
        "self",
    );
    if !out.contains("aliasing a net to itself is not allowed") {
        fail("self-alias rejection", &out);
    }
}

#[test]
fn cross_member_self_alias_rejected() {
    let out = run(
        "module top; wire [3:0] a; alias a[1:0] = a[3:2]; endmodule\n",
        "selfx",
    );
    if !out.contains("aliasing a net to itself is not allowed") {
        fail("cross-member self-alias rejection", &out);
    }
}

#[test]
fn variable_base_alias_rejected() {
    let out = run(
        "module top; logic [3:0] a; wire b; alias a[0] = b; endmodule\n",
        "varbase",
    );
    if !out.contains("aliasing") && !out.contains("net") {
        fail("variable-base alias rejection", &out);
    }
}