//! §10.4.2 (IEEE 1800-2017): an NBA targeting an INDEXED lvalue freezes its
//! index expressions at SCHEDULE time, so a loop/temp variable mutated after
//! the nonblocking statement cannot retarget the write during NBA apply
//! (#1872 P1 item 8). `freeze_lvalue_indices` previously only recursed into
//! scalar `Index` / `RangeSelect` / `MemberAccess` lvalues; a CONCATENATION
//! target (`{a[i], b[j]} <= v`), a PARENTHESIZED target, or an index living
//! in a path segment's `selects` fell through to a whole-clone and kept the
//! mutable index variable:
//!
//!   i=0; j=1; {a[i], b[j]} <= 8'hAB; i=2; j=3;
//!   // must write a[0] and b[1] (frozen i=0, j=1),
//!   // was writing a[2] and b[3] (stale at commit).
//!
//! String and wide (>64-bit) associative keys are still left UNFROZEN (their
//! key must not be folded into an integer literal). Expected lines validated
//! byte-for-byte against the reference simulator.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_nba_freeze_{}_{}", tag, std::process::id()));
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
fn concat_lvalue_freezes_schedule_indices() {
    let src = r#"
module top;
  logic [7:0] a;
  logic [7:0] b;
  int i, j;
  initial begin
    i = 0; j = 1;
    {a[i], b[j]} <= 8'hAB;
    i = 2; j = 3;
    #1 $display("R| a0=%h a1=%h a2=%h b0=%h b1=%h b2=%h b3=%h", a[0],a[1],a[2], b[0],b[1],b[2],b[3]);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(
        run("concat", src),
        vec!["a0=1 a1=x a2=x b0=x b1=1 b2=x b3=x"]
    );
}

#[test]
fn concat_nested_and_member_indices_freeze_at_schedule() {
    let src = r#"
module top;
  logic [7:0] a;
  logic [7:0][7:0] m;
  typedef struct { logic [7:0] f[4]; } s_t;
  s_t s;
  int i, j, k;
  initial begin
    i = 0; j = 1; k = 2;
    {a[i], m[i][j], s.f[k]} <= 24'hABCDEF;
    i = 3; j = 2; k = 0;
    #1 $display("R| a0=%h a3=%h m0x1=%h m3x2=%x x1=%x x0=%x", a[0], a[3], m[0][1], m[3][2], s.f[2], s.f[0]);
    #1 $finish;
  end
endmodule
"#;
    assert_eq!(
        run("combo", src),
        vec!["a0=0 a3=x m0x1=1 m3x2=x x1=ef x0=xx"]
    );
}