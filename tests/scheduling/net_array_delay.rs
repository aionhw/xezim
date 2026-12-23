// Regression test for issue #1871 item 1: a declaration net delay on an
// UNPACKED ARRAY of nets (`wire [1:0] #3 v [0:1];`) must apply per element.
//
// Before the fix, `apply_net_delays` routed delayed arrays through the
// whole-net `$netdrv`/`$netbit<i>` staged machinery, which is incompatible
// with the simulator's per-element scalar cells (const_elem_ref): every
// element's write was folded into one merged vector and the element never
// saw its own schedule, so a `#3`-delayed element read back 00 before the
// delay instead of matching the un-driven x-window and landing on time.
//
// The fix pushes the net delay directly onto each element-driving continuous
// assignment (before any whole-net staging), and records the delayed element
// cell as continuously driven so it reads x (not z) until the delay first
// resolves — matching the reference's driven-but-unresolved window.
//
// Verified byte-for-byte against reference simulators.

use std::process::Command;

fn run_xezim(src: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_netarr_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sv_path = dir.join(format!("netarr_{tag}.sv"));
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

#[test]
fn net_array_delay_applies_per_element() {
    // Two elements independently delayed by #3 after a symmetric rise delay.
    let src = r#"module top;
  wire [1:0] w [0:1];
  wire [1:0] #3 v [0:1];
  reg [1:0] d;
  assign w[0] = d;
  assign v[0] = d;
  assign v[1] = d;
  initial begin
    d = 2'b10;
    #1 $display("t1 w0=%b v0=%b v1=%b", w[0], v[0], v[1]);
    #2 $display("t3 v0=%b v1=%b", v[0], v[1]);
    d = 2'b01;
    #1 $display("t5 w0=%b v0=%b v1=%b", w[0], v[0], v[1]);
    #2 $display("t7 v0=%b v1=%b", v[0], v[1]);
  end
endmodule
"#;
    let out = run_xezim(src, "per_elem");
    assert!(
        out.contains("t1 w0=10 v0=xx v1=xx")
            && out.contains("t3 v0=10 v1=10")
            && out.contains("t5 w0=01 v0=10 v1=10")
            && out.contains("t7 v0=01 v1=01"),
        "net-array delay per element mismatch, got:\n{out}"
    );
}

#[test]
fn net_array_delay_whole_array_driver() {
    // A whole-array driver (`assign v = {..}`) still applies the element delay.
    let src = r#"module top;
  wire [1:0] #2 v [0:1];
  reg [3:0] d;
  assign v = {d[3:2], d[1:0]};
  initial begin
    d = 4'b1001;
    #1 $display("t1 v0=%b v1=%b", v[0], v[1]);
    #1 $display("t2 v0=%b v1=%b", v[0], v[1]);
    d = 4'b0011;
    #1 $display("t3 v0=%b v1=%b", v[0], v[1]);
    #1 $display("t4 v0=%b v1=%b", v[0], v[1]);
  end
endmodule
"#;
    let out = run_xezim(src, "whole");
    assert!(
        out.contains("t1 v0=xx v1=xx")
            && out.contains("t2 v0=10 v1=01")
            && out.contains("t3 v0=10 v1=01")
            && out.contains("t4 v0=00 v1=11"),
        "net-array whole-driver delay mismatch, got:\n{out}"
    );
}

#[test]
fn net_array_delay_undriven_reads_z() {
    // A delayed array with no driver reads high-impedance, not x.
    let src = r#"module top;
  wire [1:0] #3 v [0:1];
  initial begin
    $display("t0 v0=%b", v[0]);
    #1 $display("t1 v0=%b", v[0]);
  end
endmodule
"#;
    let out = run_xezim(src, "undriven");
    assert!(
        out.contains("t0 v0=zz") && out.contains("t1 v0=zz"),
        "undriven delayed net array should read z, got:\n{out}"
    );
}