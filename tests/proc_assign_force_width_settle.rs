//! #1873 Item 4 (Ch10 §10.6/§10.7): `force`/`assign` RHS width context and
//! downstream combinational settle.
//!
//! * 4a — the RHS is evaluated with the target's width context, so an
//!   unfitted operation (`x + y`) into a wider force/assign target keeps its
//!   carry/extension bits instead of using the self-determined width.
//! * 4c — after a `force`/`assign`/`release` changes its target, downstream
//!   combinational logic (a gate) re-settles so a read in the statement after
//!   it sees the propagated value.
//!
//! Expected : shown at each site. Validated byte-for-byte against reference
//! simulators (both the carry form and the gate-propagated forms).

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "xezim_pa_width_settle_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(tag: &str, args: &[&str], src: &str) -> Vec<String> {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(args)
        .arg("tb.sv")
        .output()
        .expect("run xezim");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect()
}

#[test]
fn force_rhs_uses_target_width_context() {
    // The force target is 9 bits; `x + y` over 8-bit operands produces a
    // 9-bit result whose carry must be kept (100), not dropped (00).
    let src = r#"
module top;
  logic [7:0] x = 8'hFF, y = 8'h01;
  logic [8:0] sum;
  initial begin
    force sum = x + y;
    #1;
    $display("R| sum=%h", sum);
  end
endmodule
"#;
    let got = run("width_force", &["-s", "top"], src);
    assert_eq!(got, vec!["sum=100"], "{got:?}");
}

#[test]
fn proc_assign_rhs_uses_target_width_context() {
    let src = r#"
module top;
  logic [7:0] x = 8'hFF, y = 8'h02;
  logic [8:0] sum;
  initial begin
    assign sum = x + y;
    #1;
    $display("R| sum=%h", sum);
  end
endmodule
"#;
    let got = run("width_assign", &["-s", "top"], src);
    assert_eq!(got, vec!["sum=101"], "{got:?}");
}

#[test]
fn force_release_settles_downstream_gate() {
    // A `force` on `q` must re-drive a gate whose output reads `q`, and a
    // `release` must likewise let a new procedural continuous assign drive it.
    let src = r#"
module top;
  logic q = 0;
  wire w;
  buf g(w, q);           // downstream combinational gate
  logic s1, s2;
  initial begin
    #1;
    force q = 1'b1;
    s1 = w;              // must read 1 (forced value propagated)
    release q;
    assign q = 1'b0;
    s2 = w;              // must read 0 (now driven by the assign)
    $display("R| s1=%b s2=%b", s1, s2);
  end
endmodule
"#;
    let got = run("gate_settle", &["-s", "top"], src);
    assert_eq!(got, vec!["s1=1 s2=0"], "{got:?}");
}