//! §10.4.2 (IEEE 1800-2017): a DELAYED nonblocking write to a whole signal
//! must be fitted to the destination type when it is scheduled, exactly as
//! the current-slot path is (#1872 P1 item 7). The future-time `delayed_nba`
//! queue stores the bytes verbatim and commits them in the target slot's NBA
//! region, so a raw `resize` there (a) reinterpreted an integer rvalue as a
//! `real` (r <= #5 42 -> r=0.0), (b) left X/Z in a 2-state `bit` (-> 1x0z),
//! and (c) clipped a >place-holder `string` at the table width. All three now
//! route through `fit_value_to_signal` at schedule time:
//!   * `real` converts int -> double;
//!   * a 2-state target collapses X/Z to 0/1 (b2=1000);
//!   * a `string` target is never truncated (len=200).
//! Delays are also evaluated through `eval_delay_ticks` (real/X-Z safe,
//! precision-rounded) rather than a raw `to_u64`.
//!
//! Expected lines validated byte-for-byte against the reference simulator.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_nba_fit_{}_{}", tag, std::process::id()));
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
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect()
}

#[test]
fn delayed_fits_real_and_two_state() {
    let src = r#"
module top;
  real r;
  bit [3:0] b2;
  initial begin
    r  <= #5 42;
    b2 <= #5 4'b1x0z;
    #10 $display("R| r=%f b2=%b", r, b2);
    #1 $finish;
  end
endmodule
"#;
    // r=42.0 (int -> real); b2=1000 (X/Z collapsed for the 2-state bit).
    assert_eq!(run("fit_real2s", src), vec!["r=42.000000 b2=1000"]);
}

#[test]
fn delayed_keeps_long_string() {
    let text = "X".repeat(200);
    let src = format!(
        r#"
module top;
  string s;
  initial begin
    s <= #2 "{text}";
    #5 $display("R| len=%0d", s.len());
    #1 $finish;
  end
endmodule
"#
    );
    assert_eq!(run("fit_string", &src), vec!["len=200"]);
}

#[test]
fn delayed_wide_packed_write() {
    let src = r#"
module top;
  logic [127:0] p;
  initial begin
    p <= #5 128'h0102030405060708090a0b0c0d0e0f10;
    #10 $display("R| p=%h", p);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(
        run("fit_wide", src),
        vec!["p=0102030405060708090a0b0c0d0e0f10"]
    );
}