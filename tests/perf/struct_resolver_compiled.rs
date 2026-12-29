//! §6.6.7 + §7.2: a member of a pure function's unpacked-struct result
//! (`res('{...}).V`, the shape of every struct nettype's resolved value)
//! compiles to bytecode instead of re-running the function on the AST path.
//!
//! The guard is the settle profile's per-entry histogram: every continuous
//! assign below must be a compiled entry (`contassign_c`), none an AST one
//! (`contassign_ast`). Before the scalarized inline all three were AST
//! entries. The answer is pinned too, so a compiled-but-wrong result fails.

fn run_profiled(src: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_struct_resolver_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write temporary design");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "-s",
            "top",
            path.to_str().unwrap(),
            "--no-cache",
        ])
        .env("XEZIM_PROFILE_TIMING", "1")
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .output()
        .expect("run profiled design");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "profiled design failed:\n{text}");
    text
}

/// `name=<n>` from the `[PROF] entry_hist` line; 0 when the kind is absent.
fn entry_hist(text: &str, kind: &str) -> u64 {
    let line = text
        .lines()
        .find(|l| l.starts_with("[PROF] entry_hist"))
        .unwrap_or_else(|| panic!("missing entry_hist:\n{text}"));
    line.split_whitespace()
        .find_map(|tok| tok.strip_prefix(&format!("{kind}=")))
        .map(|n| n.parse().expect("count"))
        .unwrap_or(0)
}

#[test]
fn struct_result_member_compiles() {
    let text = run_profiled(
        r#"
package ee;
  typedef struct { real V; real I; real R; } ee_t;
  function automatic ee_t res(input ee_t d[]);
    ee_t r;
    real g, itot;
    g = 0.0;
    itot = 0.0;
    foreach (d[k]) begin
      g += 1.0 / d[k].R;
      itot += d[k].V / d[k].R + d[k].I;
    end
    r.V = itot / g;
    r.R = 1.0 / g;
    r.I = itot;
    return r;
  endfunction
endpackage
module top;
  import ee::*;
  real v = 2.0, xv, xi, xr;
  assign xv = res('{'{v, 0.0, 1.0e3}, '{0.0, 0.0, 1.0e3}}).V;
  assign xi = res('{'{V: v, I: 0.0, R: 1.0e3}, '{V: 0.0, I: 0.0, R: 1.0e3}}).I;
  assign xr = res('{'{v, 0.0, 1.0e3}, '{0.0, 0.0, 1.0e3}}).R;
  initial begin
    #1 $display("R %.4f %.4f %.1f", xv, xi, xr);
    v = 4.0;
    #1 $display("R %.4f %.4f %.1f", xv, xi, xr);
  end
endmodule
"#,
    );
    assert!(text.contains("R 1.0000 0.0020 500.0"), "{text}");
    assert!(text.contains("R 2.0000 0.0040 500.0"), "{text}");
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
    assert!(entry_hist(&text, "contassign_c") >= 3, "{text}");
}

/// §11.4.1 / §13.4: assignments to local loop counters are pure. The two
/// counter forms must produce the same values on successive compiled calls.
#[test]
fn local_assignment_loop_steps_compile() {
    let text = run_profiled(r#"
module top;
  function automatic int f(input int x);
    int i, j, a;
    a=0;
    for (i=0; i<3; i=i+1)
      for (j=0; j<2; j+=1) a += x+i+j;
    return a;
  endfunction
  int x=1;
  wire [31:0] out=f(x);
  initial begin #1 $display("first=%0d",out);
    x=2; #1 $display("second=%0d",out);
  end
endmodule
"#);
    assert!(text.contains("first=15") && text.contains("second=21"), "{text}");
    assert_eq!(entry_hist(&text, "contassign_ast"), 0, "{text}");
    assert!(entry_hist(&text, "contassign_c") > 0, "{text}");
}

/// §20.8.2: both a cold branch and an executed math call retain the timed
/// process bytecode. The helper's formal deliberately shadows module state.
#[test]
fn stepped_math_uses_the_inlined_arguments() {
    let text = run_profiled(r#"
`timescale 1ns/1ns
module stepper;
  real v=81.0, x=4.0;
  int count=0, k=0;
  function automatic real f(input real v); return $sqrt(v); endfunction
  always #2 begin
    count=count+1;
    if(count==2) begin x=f(x)+$tanh(0.0); k=$rtoi(-2.75); end
    if(count<0) x=$hypot(x,v);
  end
endmodule
module top;
  stepper run();
  initial begin #7 $display("math=%0.2f count=%0d integer=%0d",run.x,run.count,run.k); $finish; end
endmodule
"#);
    assert!(text.contains("math=2.00 count=3 integer=-2"), "{text}");
    assert!(text.lines().any(|l| l.contains("[PROC-FSM] registered") && l.contains("run")), "{text}");
}

/// #2843, §7.2.1 and §7.4.6. The single-bit write must compile alongside
/// the multidimensional field access in the same process loop.
#[test]
fn packed_member_index_stays_in_bytecode() {
    let text = run_profiled(
        r#"
typedef struct packed {logic [7:0] valid; logic [7:0][5:0] dest;} sb_t;
module top;
  sb_t v;
  logic [7:0] w;
  int sum;
  initial begin
    w = 8'h5a; v = '0;
    for (int r = 0; r < 100; r++) begin
      for (int i = 0; i < 8; i++) v.valid[i] = w[i];
      v.dest[r % 8] = 6'(r);
      sum += v.dest[(r + 3) % 8] + v.valid;
      w = {w[6:0], w[7]};
    end
    $display("packed %0d %h", sum, v);
  end
endmodule
"#,
    );
    assert!(text.contains("packed 15306 d27de75c8e2860"), "{text}");
    assert!(
        text.lines().any(|l| l.contains("[PROC-LOOP]") && l.contains("compiled=true")),
        "{text}"
    );
    assert!(!text.contains("compiled=false"), "{text}");
}

/// §7.4.6. A valid carrier bit outside the member is still out of bounds.
#[test]
fn packed_member_index_cannot_write_neighboring_bits() {
    let text = run_profiled(
        r#"
module top;
  typedef struct packed {logic hi; logic [7:0] mask; logic lo;} word;
  word v;
  logic signed [4:0] idx;
  initial begin
    v = '0;
    for (int i = -1; i <= 8; i++) v.mask[i] = 1'b1;
    $display("dynamic %b", v);
    v = '0; idx = 'x;
    for (int j = 0; j < 2; j++) begin
      v.mask[idx] = 1'b1;
      v.mask[8] = 1'b1;
      v.mask[0] = 1'b1;
    end
    $display("constant %b", v);
  end
endmodule
"#,
    );
    assert!(text.contains("dynamic 0111111110"), "{text}");
    assert!(text.contains("constant 0000000010"), "{text}");
}
