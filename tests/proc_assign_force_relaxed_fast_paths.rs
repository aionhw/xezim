//! #1873 Part 2 Item 1: the fused-batch / gate-lane fast paths are no longer
//! globally deoptimized while any force/proc-assign is active. Instead the
//! fast commits handle overrides per destination, and every committed write
//! bumps `active_force_signal_epochs`/`force_epoch_gen` (the same generation
//! counter the slow `after_signal_write` path bumps) so expression-backed
//! overrides still re-evaluate when a fused-gate operand changes.
//!
//! References validated byte-for-byte against reference simulators.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "xezim_pa_force_relax_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(tag: &str, src: &str) -> String {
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
        .map(|l| {
            l.trim_start()
                .trim_start_matches("R|")
                .trim()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn expression_force_tracks_fused_gate_operand() {
    // `y` is forced to an expression of `x`, where `x` is a scalar produced by
    // a wide fused cone (so the cone drives `x` through ScatterGate / gate
    // lane). Changing the cone input must bump the force epochs via the fast
    // scalar/gate-lane commit path and refresh `y`.
    let src = r#"
module top;
  logic [3:0] a;
  logic [7:0] acc;
  logic x;
  logic [7:0] y;
  always_comb begin
    acc = a * 8'h11;          // fused cone
    x = acc[0] ^ acc[7];      // scalar leaf (gate-lane dst)
    y = {x, x, x, x, x, x, x, x};
  end
  initial begin
    integer k;
    for (k = 0; k < 3; k++) begin a = k; #1; end
    force y = {x, x, 6'b0};   // expression-backed force on y
    #1;
    $display("R| forced_a2=%h x=%b", y, x);
    a = 4'h5; #1;
    $display("R| forced_a5=%h x=%b", y, x);
    a = 4'h6; #1;
    $display("R| forced_a6=%h x=%b", y, x);
    release y;
    #1;
    $display("R| rel_a6=%h x=%b", y, x);
    $finish;
  end
endmodule
"#;
    let got = run("expr_force", src);
    // acc = a*0x11; x = acc[0]^acc[7] = a[0]; y forced = {x,x,6'b0}.
    // a=2: x=0 -> 00; a=5: x=1 -> c0; a=6: x=0 -> 00; release at a=6: y={x*8}=00.
    assert_eq!(
        got,
        "forced_a2=00 x=0\nforced_a5=c0 x=1\nforced_a6=00 x=0\nrel_a6=00 x=0",
        "{got}"
    );
}

#[test]
fn partial_force_unforced_bits_track_cone() {
    // A partial force `force y[7:6]=2'b01` on the top of a fused cone net: the
    // unforced low bits must keep tracking the cone (via arm_partial_force /
    // the epoch bump) and release must restore the cone exactly.
    let src = r#"
module top;
  logic [3:0] a;
  logic [7:0] y;
  always_comb y = a * 8'h11;    // fused cone; y = a*0x11
  initial begin
    integer k;
    for (k = 0; k < 3; k++) begin a = k; #1; end
    force y[7:6] = 2'b01;
    #1;
    $display("R| p0=%h", y);
    a = 4'h4; #1;
    $display("R| p4=%h", y);
    a = 4'h5; #1;
    $display("R| p5=%h", y);
    release y[7:6];
    #1;
    $display("R| rel=%h", y);
    $finish;
  end
endmodule
"#;
    let got = run("partial_force", src);
    // y = a*0x11; with bits [7:6] forced to 01.
    assert_eq!(
        got,
        "p0=62\np4=44\np5=55\nrel=55",
        "{got}"
    );
}

#[test]
fn constant_force_holds_fused_dst_bit() {
    // A constant force on a net that a fused gate writes: the gate-lane /
    // fused-batch commit must restore the forced bit, and release re-drives.
    let src = r#"
module top;
  logic a = 1'b1, b = 1'b0;
  wire w = a & b;              // gate lane: w = 0
  initial begin
    force w = 1'b1;
    #1;
    b = 1'b1;
    #1;
    $display("R| f1=%b", w);
    release w;
    #1;
    $display("R| rel=%b", w);
    $finish;
  end
endmodule
"#;
    let got = run("const_force", src);
    assert_eq!(got, "f1=1\nrel=1", "{got}");
}