//! §6.24.1, §13.4: a function with effects inlines where its call is the
//! operand of a cast. A cast evaluates its operand once, so the call still
//! runs once, in order. Before, the whole expression ran on the interpreter
//! (`Expr_Call_impure`). Lowered VHDL writes its checked arithmetic this way:
//! `longint'(vh_ovf(longint'(i) * 4))`.
//!
//! `chk` counts its calls and folds each argument into `trace`, so a call
//! that is dropped, repeated or reordered changes the result. A call in an
//! arm of a conditional inside a cast stays on the interpreter.
use std::process::Command;

const SRC: &str = r#"
module top;
  typedef logic signed [11:0] s12_t;
  bit clk = 0;
  int calls = 0, hits = 0, i;
  bit [31:0] trace = 0;
  bit [31:0] addr = 8;
  longint a, b;
  int c, d;
  logic signed [15:0] e;
  int arm;

  function automatic longint chk(longint v);
    calls = calls + 1;
    trace = trace * 31 + v[31:0];
    if (v > 1000000) $display("overflow %0d", v);
    return v;
  endfunction
  function automatic bit same(bit [31:0] x, longint v);
    calls = calls + 1;
    return x == v;
  endfunction

  always @(posedge clk) begin
    for (i = 0; i < 4; i = i + 1)
      if (same(addr, chk(longint'(0) + longint'(chk(longint'(i) * 4))))) hits = hits + 1;
    a = longint'(chk(3)) - longint'(chk(5));       // left before right
    b = 8'(chk(300));                              // size cast truncates
    c = s12_t'(chk(4095)) + 1;                     // named cast sign-extends
    d = int'(byte'(chk(200)));                     // nested casts
    e = $signed(chk(-7)) + $unsigned(chk(9));
  end
  // Only one arm may run.
  always @(negedge clk) arm = int'(clk ? chk(1) : chk(2));

  initial begin
    repeat (4) #5 clk = ~clk;
    #1 $display("C|%0d|%0d|%0d|%0d|%0d|%0d|%0d|%0d", calls, hits, a, b, c, d, e, arm);
    $display("T|%0d", trace);
    $finish;
  end
endmodule
"#;

/// The trace of the calls the source makes, in order.
fn expected() -> [String; 2] {
    let mut trace = 0u32;
    let mut chk = |v: i64| trace = trace.wrapping_mul(31).wrapping_add(v as u32);
    for _ in 0..2 {
        for i in 0..4 {
            chk(i * 4);
            chk(i * 4);
        }
        [3, 5, 300, 4095, 200, -7, 9, 2].into_iter().for_each(&mut chk);
    }
    // Per clock: 4 * 3 calls in the loop, 7 after it, 1 in the taken arm.
    // 300 is 44 in 8 bits, 4095 is -1 in 12 bits, 200 is -56 as a byte.
    ["C|40|2|-2|44|0|-56|2|2".into(), format!("T|{trace}")]
}

fn run(envs: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_inline_casts_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, SRC).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", path.to_str().unwrap(), "--no-cache"])
        .envs(envs.iter().copied())
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

fn result_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.starts_with("C|") || l.starts_with("T|"))
        .collect()
}

#[test]
fn an_effectful_call_in_a_cast_inlines() {
    let want = expected();
    let ast = run(&[("XEZIM_COMPILE_METHODS", "0")]);
    assert_eq!(result_lines(&ast), want, "interpreter:\n{ast}");
    let compiled = run(&[("XEZIM_FALLBACK_SITES", "1"), ("XEZIM_PROBE_INLINE", "1")]);
    assert_eq!(result_lines(&compiled), want, "compiled:\n{compiled}");
    // Only the calls in the conditional's arms stay on the interpreter.
    let arms = SRC.find("always @(negedge clk)").unwrap();
    for line in compiled.lines().filter(|l| l.contains("reason=Expr_Call_impure")) {
        let at: usize = line
            .split("bytes=")
            .nth(1)
            .and_then(|r| r.split("..").next())
            .and_then(|n| n.parse().ok())
            .expect("source range");
        assert!(at > arms, "an effectful call left the compiled path: {line}\n{compiled}");
    }
    assert!(
        !compiled.contains("[INLINE-FAIL] fn same"),
        "the compare left the compiled path:\n{compiled}"
    );
}
