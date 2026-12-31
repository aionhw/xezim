//! §6.21, §7.4, §7.5, §13.5: free functions whose array locals and array
//! formals run in frame arrays print what the interpreter prints.
//!
//! Functions take dynamic, fixed, descending and nested dynamic array
//! formals by value (§13.5.1: writes stay in the callee), as `ref`
//! (§13.5.2: the caller sees writes and resizes), as `output` (starting at
//! the default, copied out on return) and as `inout`; they declare dynamic
//! and two-dimensional locals, read and write outside them (§7.4.6) and
//! with an x index, call `new[n]` and `size()`, and recurse with a dynamic
//! local per activation (§6.21). A `ref` formal whose actual is passed
//! twice, or read by name in the body, keeps the interpreter's aliasing; a
//! queue formal stays on the interpreter. A task blocks while two forked
//! activations hold their own array locals. An input array the body never
//! assigns binds without a copy once the function runs compiled, except
//! where another actual could change it first. A static function keeps
//! its array local between calls. The expected lines are the
//! interpreter's (`XEZIM_COMPILE_METHODS=0`); compiled runs
//! (`XEZIM_METHOD_TIER=0` and the default tier) must print them exactly.

use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ns
module top;
  real d1 [];
  real d2 [][];
  int  fx [0:3];
  int  dsc [3:0];
  int  qq [$];
  int  gx [];
  real rr [];
  logic [7:0] lo [0:2];
  real vv [];
  int  ia [];
  real fz [0:2];

  function automatic real sum1(input real s[]);
    real a;
    a = 0.0;
    for (int i = 0; i < s.size(); i++) a += s[i];
    s[0] = -100.0;                    // the caller's array is untouched (§13.5.1)
    return a + s[0];
  endfunction
  function automatic int sumfix(input int s[0:3]);
    int a;
    a = 0;
    for (int i = 0; i < 4; i++) begin a += s[i]; s[i] = 0; end
    return a + s[1] + s[4] + s[-1];   // out-of-range reads give 0 (§7.4.6)
  endfunction
  function automatic int desc(input int s[3:0]);
    return s[3] * 10 + s[0];
  endfunction
  function automatic real sum2(input real s[][]);
    real a;
    a = 0.0;
    for (int i = 0; i < s.size(); i++)
      for (int k = 0; k < s[i].size(); k++) a += s[i][k] * (k + 1);
    return a + s.size() * 1000 + s[1].size() * 100 + s[7].size();
  endfunction
  function automatic void scale2(ref real s[][], input real f);
    for (int i = 0; i < s.size(); i++)
      for (int k = 0; k < s[i].size(); k++) s[i][k] = s[i][k] * f;
    s[0] = new[4];
    s[0][3] = 9.5;
  endfunction
  function automatic void grow(ref int q[], input int n);
    q = new[n];
    for (int i = 0; i < n; i++) q[i] = i * i;
  endfunction
  function automatic int outd(output real r[], input int n);
    int was0;
    was0 = r.size();                // an output starts at its default (§13.5.2)
    r = new[n];
    for (int i = 0; i < n; i++) r[i] = i + 0.25;
    return was0;
  endfunction
  function automatic void outfix(output logic [7:0] r[0:2]);
    r[1] = 8'hA5;                     // the others keep the default x
  endfunction
  function automatic void dbl(inout real v[]);
    for (int i = 0; i < v.size(); i++) v[i] = v[i] * 2.0;
  endfunction
  function automatic void reshape(inout real v[]);
    v = new[v.size() + 1];            // new[] without a source clears (§7.5.1)
    v[0] = 1.5;
  endfunction
  function automatic real locals(input int n);
    real m [][];
    logic [3:0] l [];
    int x;
    real a;
    m = new[n];
    for (int i = 0; i < n; i++) begin
      m[i] = new[i + 1];
      for (int k = 0; k <= i; k++) m[i][k] = i * 10 + k;
    end
    m[n][0] = 99.0;                   // writes outside the array are ignored
    m[0][5] = 99.0;
    l = new[2];
    l[1] = 4'd3;
    x = l[0] === 4'bxxxx;             // a 4-state element starts at x
    a = 0.0;
    for (int i = 0; i < m.size(); i++)
      for (int k = 0; k < m[i].size(); k++) a += m[i][k];
    return a + m[n][0] + m[0][1] + x * 1000 + l[1] * 100 + l[2] + l.size() * 10000;
  endfunction
  function automatic int rsum(input int a[], input int k);
    int t [];
    t = new[k + 1];
    for (int i = 0; i <= k; i++) t[i] = a[i] + k;
    if (k == 0) return t[0];
    return rsum(a, k - 1) + t[k] + t.size() * 100;  // each activation has its own t (§6.21)
  endfunction
  function automatic int alias2(ref int a[], ref int b[]);
    a[0] = 5;
    return b[0];                      // the same actual twice: b sees the write (§13.5.2)
  endfunction
  function automatic int seemod(ref int a[]);
    a[0] = 7;
    return gx[0];                     // the actual read by name sees the write
  endfunction
  function automatic int r2i(input int n);
    int a [];
    a = new[n];
    a[0] = 2.6;                       // a real converts to the element type
    return a[0];
  endfunction
  function automatic int qsum(input int q[$]);
    int a;
    a = 0;
    foreach (q[i]) a += q[i];
    q.push_back(1);
    return a + q.size();
  endfunction
  function automatic real fixr(input real s[0:2], input int i);
    return s[i];
  endfunction
  function automatic int xidx(input int s[], input logic [3:0] i);
    s[i] = 11;                        // an x index writes nothing, reads the default
    return s[i] + s[0];
  endfunction

  function automatic real peek(input real s[], input int k);
    return s[k] * 10.0 + s.size();
  endfunction
  function automatic int bump0();
    d1[0] = d1[0] + 1.0;              // runs while the call's actuals are evaluated
    return 0;
  endfunction

  function int tally();                // static: its locals persist (§6.21)
    int h [];
    if (h.size() == 0) h = new[1];
    h[0] = h[0] + 1;
    return h[0];
  endfunction

  task automatic hold(input int id, input int dly);
    int a [];
    a = new[3];
    a[0] = id;
    #(dly);
    $display("C|task %0d %0d %0d", id, a[0], a.size());
  endtask

  initial begin
    d1 = new[3]; d1[0] = 1.0; d1[1] = 2.5; d1[2] = 4.0;
    d2 = new[3];
    foreach (d2[i]) begin d2[i] = new[i + 1]; foreach (d2[i][k]) d2[i][k] = i + k * 0.5; end
    fx = '{1, 2, 3, 4};
    dsc = '{4, 3, 2, 1};
    qq = '{5, 6, 7};
    fz = '{0.5, 1.5, 2.5};
    for (int n = 0; n < 3; n++) begin
      $display("C|sum1 %0.3f %0.3f", sum1(d1), d1[0]);
      $display("C|sumfix %0d %0d", sumfix(fx), fx[0]);
      $display("C|desc %0d", desc(dsc));
      $display("C|sum2 %0.3f", sum2(d2));
      $display("C|locals %0.3f", locals(n + 1));
      $display("C|rsum %0d", rsum(fx, 3));
      $display("C|r2i %0d", r2i(2));
      $display("C|qsum %0d %0d", qsum(qq), qq.size());
      $display("C|fixr %0.3f %0.3f", fixr(fz, n), fixr(fz, 5));
      ia = new[2]; ia[0] = 3;
      $display("C|xidx %0d %0d", xidx(ia, 4'bx01x), ia[0]);
      $display("C|tally %0d", tally());
    end
    begin
      real p1, p2, after_bump;
      after_bump = 0.0;
      p1 = 0.0;
      p2 = 0.0;
      for (int n = 0; n < 40; n++) begin
        p1 += peek(d1, n % 3);
        // Check execution-mode parity for a side effect in another actual.
        // Then observe the array after the mutation in a separate statement.
        p2 += peek(d1, bump0());
        after_bump += peek(d1, 0);
        d1[1] = d1[1] + 0.5;
      end
      $display("C|after %0.3f", after_bump);
      $display("C|peek %0.3f %0.3f %0.3f", p1, p2, d1[0]);
    end
    scale2(d2, 2.0);
    $display("C|scale2 %0d %0d %0.3f %0.3f %0.3f", d2.size(), d2[0].size(), d2[0][3], d2[1][1], d2[2][2]);
    grow(gx, 4);
    $display("C|grow %0d %0d %0d", gx.size(), gx[1], gx[3]);
    $display("C|outd %0d %0d %0.3f", outd(rr, 3), rr.size(), rr[2]);
    $display("C|outd %0d %0d %0.3f", outd(rr, 2), rr.size(), rr[1]);
    outfix(lo);
    $display("C|outfix %h %h %h", lo[0], lo[1], lo[2]);
    vv = new[2]; vv[0] = 1.0; vv[1] = 3.0;
    dbl(vv);
    $display("C|dbl %0.3f %0.3f", vv[0], vv[1]);
    reshape(vv);
    $display("C|reshape %0d %0.3f %0.3f", vv.size(), vv[0], vv[1]);
    ia = new[2];
    $display("C|alias2 %0d %0d", alias2(ia, ia), ia[0]);
    $display("C|seemod %0d %0d", seemod(gx), gx[0]);
    fork
      hold(1, 3);
      hold(2, 1);
    join
    $display("C|done");
  end
endmodule
"#;

const EXPECTED: &[&str] = &[
    "C|sum1 -92.500 1.000",
    "C|sumfix 10 1",
    "C|desc 41",
    "C|sum2 3220.000",
    "C|locals 21300.000",
    "C|rsum 916",
    "C|r2i 3",
    "C|qsum 22 3",
    "C|fixr 0.500 0.000",
    "C|xidx 3 3",
    "C|tally 1",
    "C|sum1 -92.500 1.000",
    "C|sumfix 10 1",
    "C|desc 41",
    "C|sum2 3220.000",
    "C|locals 21321.000",
    "C|rsum 916",
    "C|r2i 3",
    "C|qsum 22 3",
    "C|fixr 1.500 0.000",
    "C|xidx 3 3",
    "C|tally 2",
    "C|sum1 -92.500 1.000",
    "C|sumfix 10 1",
    "C|desc 41",
    "C|sum2 3220.000",
    "C|locals 21384.000",
    "C|rsum 916",
    "C|r2i 3",
    "C|qsum 22 3",
    "C|fixr 2.500 0.000",
    "C|xidx 3 3",
    "C|tally 3",
    "C|after 8720.000",
    "C|peek 5070.000 8320.000 41.000",
    "C|scale2 3 4 9.500 3.000 6.000",
    "C|grow 4 1 9",
    "C|outd 0 3 2.250",
    "C|outd 0 2 1.250",
    "C|outfix xx a5 xx",
    "C|dbl 2.000 6.000",
    "C|reshape 3 1.500 0.000",
    "C|alias2 5 5",
    "C|seemod 7 7",
    "C|task 2 2 3",
    "C|task 1 1 3",
    "C|done",
];

fn run(src: &str, envs: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_frame_arrays_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args([
        "--simulate",
        "-s",
        "top",
        path.to_str().unwrap(),
        "--no-cache",
    ]);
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
    text.lines().filter(|l| l.starts_with("C|")).collect()
}

#[test]
fn frame_array_functions_match_interpreter() {
    let ast = run(SRC, &[("XEZIM_COMPILE_METHODS", "0")]);
    assert_eq!(result_lines(&ast), EXPECTED, "interpreter:\n{ast}");
    let compiled = run(
        SRC,
        &[("XEZIM_METHOD_TIER", "0"), ("XEZIM_FALLBACK_SITES", "1")],
    );
    assert_eq!(result_lines(&compiled), EXPECTED, "compiled:\n{compiled}");
    let default = run(SRC, &[]);
    assert_eq!(result_lines(&default), EXPECTED, "default:\n{default}");
    for f in [
        "sum1", "sumfix", "desc", "sum2", "locals", "fixr", "xidx", "scale2", "grow", "outd",
        "outfix", "dbl", "reshape", "peek",
    ] {
        assert!(
            compiled.contains(&format!("runs-compiled scope=__free_fn__.{f}\n")),
            "`{f}` did not run as a compiled method:\n{compiled}"
        );
    }
    // A `ref` actual read by name in the body cannot be copied.
    assert!(
        !compiled.contains("runs-compiled scope=__free_fn__.seemod\n"),
        "`seemod` ran compiled:\n{compiled}"
    );
}
