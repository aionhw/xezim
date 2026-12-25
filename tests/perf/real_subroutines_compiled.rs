//! §13.4, §13.5, §7.4.2: module subroutines with `real` results, `real`
//! formals (input, output and inout), inout integral formals and local real
//! or int matrices run compiled, with output identical to the interpreter.
//!
//! An event block calls a task with real inputs and real output formals, a
//! local `real m[0:N-1][0:1]` and `int q[1:2][0:2]` read and written at
//! run-time indices (some out of range, §7.4.6), and stores into a module
//! matrix at run-time indices; it calls real functions (`$exp`, a result
//! variable, an integral `return` converted to real, recursion) and
//! functions with output and inout formals. The block stays compiled: the
//! task and the non-recursive functions inline into it. The initial block
//! calls the same functions on the interpreter, whose bodies run as
//! compiled methods (`XEZIM_METHOD_TIER=0`), and a task with a delay. The
//! expected lines are the interpreter's (`XEZIM_COMPILE_METHODS=0` on the
//! unchanged tree); a compiled run must print them exactly.

use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ns
module top;
  localparam int N = 3;
  real lam [0:N-1];
  real st [0:N-1];
  real M [0:1][0:2];
  int  trig = 0;
  real hold = 0.0;
  int  cnt = 0;
  byte bq = 0;

  function automatic real phi1(input real z);
    if (z > -1.0e-5 && z < 1.0e-5)
      return 1.0 + z * (0.5 + z * (1.0 / 6.0 + z / 24.0));
    return ($exp(z) - 1.0) / z;
  endfunction
  function automatic real half(input int k);
    return k / 2;
  endfunction
  function automatic real pick(input real x);
    pick = 3;
    if (x > 1.0) pick = x * 0.5;
  endfunction
  function automatic real fact(input int n);
    if (n <= 1) return 1.0;
    return n * fact(n - 1);
  endfunction
  function automatic real split(input real x, output real frac);
    frac = x - $floor(x);
    return $floor(x);
  endfunction
  function automatic int publish(input real y, inout real last);
    real d;
    d = y - last;
    if (d < 0.0) d = -d;
    if (d > 1.0e-3) begin
      last = y;
      return 1;
    end
    return 0;
  endfunction
  function automatic int bump(input int by, inout int v);
    v = v + by;
    return v * 2;
  endfunction
  // Real inputs and outputs, a local real matrix with run-time indices
  // (some out of range), a local int matrix, and stores into a module
  // matrix at run-time indices.
  task automatic advance(input real h, input int sel, output real y, output real dy);
    int i, k;
    real e;
    real m [0:N-1][0:1];
    int  q [1:2][0:2];
    for (i = 0; i < N; i = i + 1) begin
      e = $exp(lam[i] * h);
      m[i][0] = e;
      m[i][1] = h * phi1(lam[i] * h);
      q[1 + i % 2][i] = -i * sel;
    end
    m[sel][2] = 9.0;            // out of range: no store
    y = m[sel + 1][0] + m[sel + 3][0];
    dy = 0.0;
    for (k = 0; k < N; k = k + 1) begin
      st[k] = m[k][0] * st[k] + m[k][1];
      dy = dy + lam[k] * st[k] + q[1 + k % 2][k];
      M[k % 2][k + sel - 1] = st[k] + y;
    end
  endtask

  task automatic settle(input real d, output real y);
    #(d);
    y = d * 2.0 + $realtime;
  endtask

  function automatic string hx(input real r);
    return $sformatf("%016h", $realtobits(r));
  endfunction

  real y, dy, fr, wh, rp;
  int  pubs, bv;
  always @(trig) begin
    advance(0.1 * trig + 1.0e-6, trig % 3, y, dy);
    wh = split(y * 7.0 + trig, fr);
    pubs = publish(y, hold);
    bv = bump(trig, cnt);
    rp = phi1(-0.5 * trig) + half(trig) + pick(0.4 * trig) + fact(trig % 6);
    $display("C|%0d|%s|%s|%s|%s|%s|%0d|%s|%0d|%0d|%s|%s|%s|%s|%s|%s",
             trig, hx(y), hx(dy), hx(wh), hx(fr), hx(hold), pubs, hx(rp), bv, cnt,
             hx(st[0]), hx(st[2]), hx(M[0][0]), hx(M[1][1]), hx(M[0][2]), hx(M[1][2]));
  end

  initial begin
    lam[0] = -2.0; lam[1] = -0.7; lam[2] = -11.0;
    for (int i = 0; i < N; i++) st[i] = 0.5 * i;
    for (int i = 0; i < 2; i++) for (int j = 0; j < 3; j++) M[i][j] = 0.0;
    repeat (7) begin
      #1 trig = trig + 1;
    end
    #1;
    // The same subroutines called from an initial block (interpreted or a
    // compiled method body).
    $display("I|%s|%s|%s|%s|%0d|%0d", hx(phi1(-0.25)), hx(half(5)), hx(pick(2.5)), hx(fact(5)),
             publish(4.0, hold), bump(3, cnt));
    wh = split(2.75, fr);
    $display("I|%s|%s|%s|%0d", hx(wh), hx(fr), hx(hold), cnt);
    bv = bump(1, bq);
    $display("I|%0d|%0d", bv, bq);
    settle(0.5, fr);
    $display("I|%s|%0t", hx(fr), $time);
    $finish;
  end
endmodule
"#;

const EXPECTED: &[&str] = &[
    "C|1|3fd54db328feab9c|c01f9d9538af04cb|4008000000000000|3fd51fe61ef6b140|3fd54db328feab9c|1|401325d340e41a7e|2|1|3fb733e264118fd0|3fd92f5d0dfeca8e|3fdb1aabc2030f90|3feca9201ce50f6c|3fe73e881b7ebb15|0000000000000000",
    "C|2|0000000000000000|c0209615cdab4d71|4000000000000000|0000000000000000|0000000000000000|1|401a874a9c9d310c|6|3|3fcce04e5df387c3|3fbfdb33af36d4d9|3fdb1aabc2030f90|3feca9201ce50f6c|3fe73e881b7ebb15|3fe5a0de01baf94c",
    "C|3|3fe9f04d2ec2f6f8|c002485bc5908fca|4020000000000000|3fe5921c4754c0c0|3fe9f04d2ec2f6f8|1|40203c5f1f57bf93|12|6|3fd65ca1bef91f28|3fb796dd1f7a1b57|3fdb1aabc2030f90|3feca9201ce50f6c|3fe73e881b7ebb15|3fe5a0de01baf94c",
    "C|4|3f8924ca8aa453ca|c0162b1002deade2|4010000000000000|3fb60031394fc940|3f8924ca8aa453ca|1|403b3b7a22290d4b|20|10|3fdbab579c523ee0|3fb746d02d8c3720|3fdc747df0a7617e|3fef59fd36c0454e|3fba6b697ee0c199|3fe5a0de01baf94c",
    "C|5|0000000000000000|c021720cfdf4b136|4014000000000000|0000000000000000|0000000000000000|1|405ed77fa5d3244e|30|15|3fde6825fe7d90c2|3fb745d27edb1183|3fdc747df0a7617e|3fef59fd36c0454e|3fba6b697ee0c199|3ff1a87851b27e5f",
    "C|6|3fe506861674d486|c006af36c2b92965|4024000000000000|3fe32daa9d31cfa0|3fe506861674d486|1|40161123ac444302|42|21|3fdf85285f9aa71e|3fb745d174b9e59a|3fdc747df0a7617e|3fef59fd36c0454e|3fba6b697ee0c199|3ff1a87851b27e5f",
    "C|7|3f3dad188c35fefa|c0179e75628cc5f6|401c000000000000|3f69f7757aaf4000|3f3dad188c35fefa|1|4016b5562749582c|56|28|3fdfe1b52053e6e7|3fb745d1745d2208|3fdfe9206676f467|3ff4c58a7fdeecd0|3fb7637e8ce95807|3ff1a87851b27e5f",
    "I|3fec5041854df7d4|4000000000000000|3ff4000000000000|405e000000000000|1|62",
    "I|4000000000000000|3fe8000000000000|4010000000000000|31",
    "I|2|1",
    "I|4024000000000000|9",
];

fn run(src: &str, envs: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_real_subr_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", path.to_str().unwrap(), "--no-cache"]);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

fn result_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.starts_with("C|") || l.starts_with("I|") || l.starts_with("R|"))
        .collect()
}

#[test]
fn real_subroutines_match_interpreter() {
    let ast = run(SRC, &[("XEZIM_COMPILE_METHODS", "0")]);
    assert_eq!(result_lines(&ast), EXPECTED, "interpreter:\n{ast}");
    let compiled = run(
        SRC,
        &[
            ("XEZIM_METHOD_TIER", "0"),
            ("XEZIM_FALLBACK_SITES", "1"),
            ("XEZIM_PROBE_INLINE", "1"),
        ],
    );
    assert_eq!(result_lines(&compiled), EXPECTED, "compiled:\n{compiled}");
    let default = run(SRC, &[]);
    assert_eq!(result_lines(&default), EXPECTED, "default:\n{default}");
    // The task and every function but the recursive `fact` inline into the
    // event block; only the `fact` call is handed to the interpreter.
    assert!(
        !compiled.contains("[INLINE-FAIL] task"),
        "a task call left the event block's compiled path:\n{compiled}"
    );
    let impure: Vec<&str> = compiled
        .lines()
        .filter(|l| l.contains("Expr_Call_impure"))
        .collect();
    assert_eq!(impure.len(), 1, "calls handed to the interpreter:\n{compiled}");
    for f in ["phi1", "half", "pick", "publish", "bump", "split", "fact"] {
        assert!(
            compiled.contains(&format!("runs-compiled scope=__free_fn__.{f}")),
            "`{f}` did not run as a compiled method:\n{compiled}"
        );
    }
}

/// A task with `real` output formals called from an event block, the shape
/// of a model that returns several results from one helper: the call
/// inlines, so neither it nor the block falls back to the interpreter.
const OUTPUT_TASK: &str = r#"
`timescale 1ns/1ns
module top;
  real u = 0.0, a = 0.0, b = 0.0, s = 0.0;
  int  n = 0;
  task automatic step(input real x, output real lo, output real hi);
    real t;
    t = $sqrt(x * x + 1.0);
    lo = x - t;
    hi = x + t;
  endtask
  always @(u) begin
    step(u, a, b);
    s = s + a * b;
    n = n + 1;
  end
  initial begin
    repeat (5) #1 u = u + 0.75;
  end
  // Keep reporting outside the compiled stimulus replay. The probe
  // checks the task and event block, not the display and finish tasks.
  initial begin
    #6 $display("R|%0d|%016h|%016h|%016h", n, $realtobits(a), $realtobits(b), $realtobits(s));
    $finish;
  end
endmodule
"#;

#[test]
fn real_output_task_keeps_event_block_compiled() {
    let ast = run(OUTPUT_TASK, &[("XEZIM_COMPILE_METHODS", "0")]);
    let compiled = run(
        OUTPUT_TASK,
        &[("XEZIM_FALLBACK_SITES", "1"), ("XEZIM_PROBE_INLINE", "1")],
    );
    assert_eq!(result_lines(&compiled), result_lines(&ast), "compiled:\n{compiled}");
    assert_eq!(
        result_lines(&compiled),
        ["R|5|bfc0c60a033a7b30|401e86305019d3da|c014000000000001"],
        "compiled:\n{compiled}"
    );
    assert!(
        !compiled.lines().any(|l| l.starts_with("[FALLBACK]") || l.starts_with("[INLINE-FAIL]")),
        "the event block or its task call fell back:\n{compiled}"
    );
}
