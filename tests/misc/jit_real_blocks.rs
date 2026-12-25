//! §6.12, §11.3.1, §20.3, §20.8.2, §9.4.5: edge blocks of `real` arithmetic
//! run as native code under `XEZIM_JIT=1` (a `--features jit` build), with
//! every register typed real or integral at compile time (`jit_real`). The
//! native run must print exactly what the four-state VM prints: every line,
//! including the `$realtobits` patterns, so a NaN, a signed zero, a
//! rounding or a conversion that differs in one bit fails.
//!
//! The designs cover the event-driven exact-update shape (`$realtime`,
//! `$exp`, `$sqrt`, a real `<= #(d)` re-arm and a `$display` beside native
//! code), conversions in both directions (signed, unsigned, x bits, ties
//! away from zero, overflow, shortreal, byte), every real math function, a
//! real condition, an unknown ternary condition, division by zero and NaN
//! comparisons, `$time`/`$stime`/`$realtime` under a scaled timescale and in
//! a sub-instance, a loop, and a forced real target; real stores and their
//! change detection; real nonblocking assignments; branches on a real
//! constant; narrowing moves of a real; `**` with a real operand; the
//! wake order around native plain-real stores; and combinational entries
//! with real values.

use std::process::Command;

/// Run `src` (top `top`) with `env`; return (stdout, stderr).
fn run(src: &str, env: &[(&str, &str)]) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_jit_real_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"])
        .arg(&path);
    for v in [
        "XEZIM_JIT",
        "XEZIM_JIT_REAL",
        "XEZIM_JIT_PLAIN_NATIVE",
        "XEZIM_AOT",
        "XEZIM_JIT_VERBOSE",
        "XEZIM_JIT_HOT",
        "XEZIM_TS_JIT",
    ] {
        cmd.env_remove(v);
    }
    // Every block native from its first wake, unless a test asks for
    // on-demand compilation.
    cmd.env("XEZIM_JIT_EAGER", "1");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "simulation failed:\n{stdout}\n{stderr}"
    );
    (stdout, stderr)
}

/// On-demand compilation: two wakes on the VM, then native code from the end
/// of that time slot on.
const ON_DEMAND: [(&str, &str); 3] =
    [("XEZIM_JIT", "1"), ("XEZIM_JIT_EAGER", "0"), ("XEZIM_JIT_HOT", "2")];

/// The simulation's own output: the banner lines name the build.
fn body(stdout: &str) -> String {
    stdout
        .lines()
        .filter(|l| !l.starts_with("===") && !l.starts_with("git "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The VM run, the native run with real blocks kept off the JIT, the native
/// run with plain-real stores through their bridge, the native run, and the
/// run that compiles each block on demand after its second wake must agree
/// line for line; in a JIT build, every edge block must have compiled.
fn check(src: &str, blocks: usize) -> String {
    let (vm, _) = run(src, &[("XEZIM_JIT", "0")]);
    let (int_only, _) = run(src, &[("XEZIM_JIT", "1"), ("XEZIM_JIT_REAL", "0")]);
    let (bridged, _) = run(src, &[("XEZIM_JIT", "1"), ("XEZIM_JIT_PLAIN_NATIVE", "0")]);
    let (native, log) = run(src, &[("XEZIM_JIT", "1"), ("XEZIM_JIT_VERBOSE", "1")]);
    let (on_demand, _) = run(src, &ON_DEMAND);
    let vm = body(&vm);
    assert!(vm.lines().count() > 2, "no output:\n{vm}");
    assert_eq!(body(&int_only), vm, "XEZIM_JIT_REAL=0 differs from the VM");
    assert_eq!(body(&bridged), vm, "XEZIM_JIT_PLAIN_NATIVE=0 differs from the VM");
    assert_eq!(body(&native), vm, "the native run differs from the VM");
    assert_eq!(body(&on_demand), vm, "on-demand compilation differs from the VM");
    let want = format!("compiled {blocks}/{blocks} edge blocks");
    assert!(log.contains(&want), "expected `{want}`:\n{log}");
    vm
}

const EXACT: &str = r#"`timescale 1fs/1fs
module top;
  real u = 0.0;
  real s0 = 0.0, s1 = 0.0, t_last = 0.0;
  int  wake = 0, gen = 0, n_wake = 0;
  localparam real L0 = -2.0e5, L1 = -4.3e7, B0 = 3.0e3, B1 = 4.0e2, TOL = 1.0e-5;
  real h, z, e, p, bnd, h_next, d0, d1;
  always @(u or wake) begin : step
    n_wake = n_wake + 1;
    if ($realtime > t_last) begin
      h = ($realtime - t_last) * 1.0e-15;
      z = L0 * h; e = $exp(z); p = (z > -1.0e-5 && z < 1.0e-5) ? 1.0 + 0.5 * z : (e - 1.0) / z;
      s0 = e * s0 + h * p * B0 * u;
      z = L1 * h; e = $exp(z); p = (z > -1.0e-5 && z < 1.0e-5) ? 1.0 + 0.5 * z : (e - 1.0) / z;
      s1 = e * s1 + h * p * B1 * u;
    end
    t_last = $realtime;
    d0 = L0 * s0 + B0 * u; d1 = L1 * s1 + B1 * u;
    bnd = (d0 < 0.0 ? -d0 : d0) * -L0 + (d1 < 0.0 ? -d1 : d1) * -L1;
    h_next = (bnd > 0.0) ? $sqrt(2.0 * TOL / bnd) : 1.0e-6;
    if (h_next > 1.0e-9) h_next = 1.0e-9;
    gen = gen + 1;
    if ((n_wake & 127) == 0)
      $display("CHECK wake=%0d t=%0t s0=%h s1=%h", n_wake, $realtime, $realtobits(s0), $realtobits(s1));
    wake <= #(h_next * 1.0e15) gen;
  end
  initial begin
    repeat (4) begin
      u = 1.0 - u;
      #(2.0e8);
    end
    $display("CHECK wakes=%0d s0=%h s1=%h h=%h", n_wake, $realtobits(s0), $realtobits(s1), $realtobits(h_next));
    $finish;
  end
endmodule
"#;

const CONVERSIONS: &str = r#"`timescale 1ns/1ps
module top;
  real r0 = 0.0, r1 = 0.0, r2 = 0.0, r3 = 0.0, r4 = 0.0, r5 = 0.0, r6 = 0.0;
  real rt = 0.0, rq = 0.0, rz = 0.0, rn = 0.0, rf = 0.0, rd = 0.0;
  shortreal sr = 0.0;
  int i0 = 0, i1 = 0, i2 = 0, si = -5, trig = 0;
  int unsigned big = 32'hF000_0001;
  logic [7:0] lx = 8'b1x01_0011;
  logic c1 = 1'bx;
  logic [63:0] t64 = 0; logic [31:0] t32 = 0;
  real m [0:21];
  always @(trig) begin
    r0 = trig * 1.25 - 0.5;
    r1 = si * 1.5 + big;
    r2 = lx + 0.5;
    i0 = r0 * 3.0;
    i1 = -r1 / 7.0;
    i2 = r0 < lx;
    sr = r1 / 3.0;
    r3 = (r0 > 1.0) ? r0 : -r0;
    r4 = c1 ? r0 : r0;
    r5 = c1 ? r0 : r1;
    r6 = -(r0 - r0);
    rz = r0 / 0.0;
    rn = (r0 - r0) / 0.0;
    rq = (rn == rn) + (rn != rn) * 2 + (rn < 1.0) * 4 + (rz > 1.0e300) * 8;
    if (r0) rf = rf + 1.0; else rf = rf - 1.0;
    rt = $realtime;
    t64 = $time;
    t32 = $stime;
    rd = $ln(r0 + 3.0) + $log10(r0 + 3.0) + $log2(r0 + 3.0) + $exp(-r0)
       + $sin(r0) + $cos(r0) + $tan(r0) + $atan(r0) + $sinh(r0 / 4.0)
       + $cosh(r0 / 4.0) + $tanh(r0) + $asinh(r0) + $acosh(r0 + 2.0)
       + $atanh(r0 / 100.0) + $asin(r0 / 100.0) + $acos(r0 / 100.0)
       + $pow(r0 + 1.0, 1.5) + $atan2(r0, 3.0) + $hypot(r0, 2.0)
       + $floor(r0) + $ceil(r0) + $sqrt(r0 + 4.0);
    r6 <= #(r0 + 0.25) r0 * 2.0;
  end
  initial begin
    repeat (6) begin
      #1.7 trig = trig + 1;
      #0.5;
      $display("T=%0t r0=%h r1=%h r2=%h i0=%0d i1=%0d i2=%0d sr=%h r3=%h r4=%h r5=%h",
               $realtime, $realtobits(r0), $realtobits(r1), $realtobits(r2), i0, i1, i2,
               $shortrealtobits(sr), $realtobits(r3), $realtobits(r4), $realtobits(r5));
      $display("  r6=%h rz=%h rn=%h rq=%h rf=%h rt=%h t64=%0d t32=%0d rd=%h",
               $realtobits(r6), $realtobits(rz), $realtobits(rn), $realtobits(rq), $realtobits(rf),
               $realtobits(rt), t64, t32, $realtobits(rd));
      #3;
      $display("  later r6=%h", $realtobits(r6));
    end
    $finish;
  end
endmodule
"#;

const CONTROL: &str = r#"`timescale 1ns/1ps
module sub(input int go);
  real t_sub = 0.0;
  int n_sub = 0;
  always @(go) begin
    t_sub = $realtime;
    n_sub = $time;
  end
endmodule
module top;
  real acc = 0.0, fr = 0.0, neg = 0.0, big = 0.0, lim = 0.0, k = 0.0;
  shortreal sh = 0.0;
  int go = 0, iv = -7, n = 0, rint = 0, rneg = 0, rbig = 0;
  byte b8 = 0;
  logic [15:0] u16 = 16'hFFFE;
  sub u_sub(.go(go));
  always @(go) begin
    acc = 0.0;
    k = 0.5;
    for (n = 0; n < go + 3; n = n + 1) begin
      acc = acc + k * n;
      if (acc > 4.0) k = k / 2.0; else k = k * 1.5;
    end
    fr = iv;
    sh = u16;
    neg = -2.5 * go;
    rint = neg;
    rneg = -0.5 - go;
    big = 1.0e30 * go;
    rbig = big;
    b8 = acc * 10.0;
    lim = (acc > 3.0 && k < 1.0) ? acc : (k > 0.6 || acc < 0.0) ? -k : 0.25;
  end
  initial begin
    force fr = 42.0;
    repeat (5) begin
      #1.25 go = go + 1;
      #1;
      $display("go=%0d acc=%h k=%h fr=%h sh=%h neg=%h rint=%0d rneg=%0d big=%h rbig=%0d b8=%0d lim=%h",
               go, $realtobits(acc), $realtobits(k), $realtobits(fr), $shortrealtobits(sh),
               $realtobits(neg), rint, rneg, $realtobits(big), rbig, b8, $realtobits(lim));
      $display("  sub t=%h n=%0d", $realtobits(u_sub.t_sub), u_sub.n_sub);
      if (go == 3) release fr;
    end
    $finish;
  end
endmodule
"#;

/// Real stores from native code (§6.12, §10.4.1, §9.4.2): a value equal to
/// the stored one (no event), a signed zero that flips (a change, since the
/// compare is on bits), a NaN with the same and then another payload, a
/// value that changes every wake, a `shortreal` target, and a target that is
/// forced and released. Each target has an `always @` reader, one also a
/// waiting process and a `$monitor`, so a missed or a spurious change shows
/// in the counts.
const STORES: &str = r#"`timescale 1ns/1ps
module top;
  real ra = 0.0, rb = 0.0, rc = 0.0, rq = 0.0, rf = 0.0, n1, n2;
  shortreal rs = 0.0;
  int go = 0, na = 0, nb = 0, nc = 0, nq = 0, ns = 0, nf = 0, nw = 0;
  always @(go) begin
    ra = 1.5;
    rb = (go & 1) ? 0.0 : -0.0;
    rc = rc + 0.25;
    rq = (go < 3) ? n1 : n2;
    rs = rc / 3.0;
    rf = rc * 2.0;
  end
  always @(ra) na = na + 1;
  always @(rb) nb = nb + 1;
  always @(rc) nc = nc + 1;
  always @(rq) nq = nq + 1;
  always @(rs) ns = ns + 1;
  always @(rf) nf = nf + 1;
  initial forever begin
    @(rb);
    nw = nw + 1;
  end
  initial $monitor("M ra=%h rb=%h", $realtobits(ra), $realtobits(rb));
  initial begin
    n1 = $bitstoreal(64'h7ff8_0000_0000_0001);
    n2 = $bitstoreal(64'h7ff8_0000_0000_0002);
    repeat (6) begin
      #1 go = go + 1;
      #1;
      $display("go=%0d ra=%h rb=%h rc=%h rq=%h rs=%h rf=%h n=%0d,%0d,%0d,%0d,%0d,%0d,%0d", go,
               $realtobits(ra), $realtobits(rb), $realtobits(rc), $realtobits(rq),
               $shortrealtobits(rs), $realtobits(rf), na, nb, nc, nq, ns, nf, nw);
      if (go == 2) force rf = 7.0;
      if (go == 4) release rf;
    end
    $finish;
  end
endmodule
"#;

/// `<=` with a real value or to a real target (§10.4.2, §6.12): real to
/// real, real to `int`, `shortreal` and `logic [7:0]`, `int` to real, and
/// two assignments to one target in a block (the last one wins), with an
/// `always @` reader of a real target.
const NBA: &str = r#"`timescale 1ns/1ps
module top;
  real rn = 0.5, rm = 0.0, rw = 0.0;
  int ii = 3, in_ = 0, go = 0, nrn = 0;
  shortreal sn = 0.0;
  logic [7:0] l8 = 0;
  always @(go) begin
    rn <= rn * 1.5 + go;
    in_ <= rn * 2.0;
    rm <= ii - go;
    rw <= rn;
    rw <= -rn - 0.25;
    sn <= rn / 3.0;
    l8 <= rn * 100.0;
  end
  always @(rn) nrn = nrn + 1;
  initial begin
    repeat (6) begin
      #1 go = go + 1;
      #1;
      $display("go=%0d rn=%h in=%0d rm=%h rw=%h sn=%h l8=%0d nrn=%0d", go, $realtobits(rn), in_,
               $realtobits(rm), $realtobits(rw), $shortrealtobits(sn), l8, nrn);
    end
    $finish;
  end
endmodule
"#;

/// A branch on `==` against a real constant (§11.4.5, §12.4): a real
/// against 0.0 and -0.5, an `int` against 2.0, a real against an integer
/// constant, and a vector with an x bit against 9.0.
const REAL_CONST_BRANCH: &str = r#"`timescale 1ns/1ps
module top;
  real r = 0.0, out = 0.0;
  int go = 0, i = 0, hits = 0;
  logic [3:0] lx = 4'b10x1;
  always @(go) begin
    r = (go - 3) * 0.5;
    i = go;
    if (r == 0.0) hits = hits + 1;
    if (r == -0.5) out = out + 1.0; else out = out - 0.25;
    if (i == 2.0) out = out * 2.0;
    if (r == 1) out = out + 10.0;
    if (lx == 9.0) out = out + 100.0;
  end
  initial begin
    repeat (7) begin
      #1 go = go + 1;
      #1;
      $display("go=%0d r=%h out=%h hits=%0d", go, $realtobits(r), $realtobits(out), hits);
    end
    $finish;
  end
endmodule
"#;

/// A real narrowed in a move (§6.12.2, §10.7): automatic locals assigned
/// to `byte`, `int`, `shortint`, a part-select and a 64-bit vector, so the
/// compiler emits resizing moves and a real-to-integer conversion; values
/// round half away from zero and wrap.
const NARROWING_MOVE: &str = r#"`timescale 1ns/1ps
module top;
  real r = 0.0, back = 0.0;
  int go = 0, i = 0;
  byte b = 0;
  shortint s = 0;
  logic [11:0] l12 = 0;
  logic [63:0] l64 = 0;
  always @(posedge go[0] or negedge go[0]) begin : blk
    automatic real t;
    automatic int k;
    t = r * -2.5 + go * 0.5 - 0.5;
    b = t;
    k = t;
    s = t * 1000.0;
    l12[9:2] = t;
    l64 = t * 1.0e17;
    i = k + b;
    r = t;
    back = k;
  end
  initial begin
    r = 1.0;
    repeat (8) begin
      #1 go = go + 1;
      #1;
      $display("go=%0d r=%h b=%0d k+b=%0d s=%0d l12=%0d l64=%h back=%h", go, $realtobits(r), b, i, s,
               l12, l64, $realtobits(back));
    end
    $finish;
  end
endmodule
"#;

/// `**` with a real operand (§11.4.3): real and integral bases and
/// exponents, a negative base (NaN), 0.0 to a negative power (infinity),
/// a zero exponent, and a real power stored to an `int`.
const POWER: &str = r#"`timescale 1ns/1ps
module top;
  real r = 0.0, p1 = 0.0, p2 = 0.0, p3 = 0.0, p4 = 0.0, p5 = 0.0, p6 = 0.0;
  int go = 0, i = 0, ip = 0;
  always @(posedge go[0] or negedge go[0]) begin
    r = go * 1.25 - 3.0;
    i = go - 2;
    p1 = r ** 2.5;
    p2 = 2 ** r;
    p3 = i ** 0.5;
    p4 = r ** i;
    p5 = (r - r) ** -1.0;
    p6 = -r ** 0.0;
    ip = r ** 2;
  end
  initial begin
    repeat (7) begin
      #1 go = go + 1;
      #1;
      $display("go=%0d p=%h,%h,%h,%h,%h,%h ip=%0d", go, $realtobits(p1), $realtobits(p2),
               $realtobits(p3), $realtobits(p4), $realtobits(p5), $realtobits(p6), ip);
    end
    $finish;
  end
endmodule
"#;

/// Native stores to plain reals defer their bookkeeping to the next
/// instruction that could observe it (§4.4, §9.2, §10.4.1). The order in
/// which readers wake must stay the VM's: stores to reals interleaved with
/// an `int` store, a store order that depends on a branch, a value changed
/// and changed back in one activation, stores inside a loop, and readers of
/// every kind: `always @` blocks that print when they wake, a continuous
/// assignment, a `wait`, and an event control in a process.
const PLAIN_ORDER: &str = r#"`timescale 1ns/1ps
module top;
  real ra = 0.0, rb = 0.0, rc = 0.0, rl = 0.0;
  int go = 0, ib = 0, nw = 0, nl = 0;
  real rsum;
  assign rsum = ra + rb;
  always @(go) begin
    ra = go * 0.5;
    ib = go;
    rb = go * -0.25;
    if (go & 1) begin
      rc = rc + 1.0;
      ra = ra + 0.125;
    end else begin
      ra = ra - 0.125;
      rc = rc - 0.5;
    end
    rb = rb + 1.0;
    rb = rb - 1.0;
    for (int k = 0; k < 3; k++) rl = rl + k * 0.5;
  end
  always @(ra) $display("  wake ra=%h", $realtobits(ra));
  always @(ib) $display("  wake ib=%0d", ib);
  always @(rb) $display("  wake rb=%h", $realtobits(rb));
  always @(rc) $display("  wake rc=%h", $realtobits(rc));
  always @(rl) nl = nl + 1;
  always @(rsum) $display("  wake rsum=%h", $realtobits(rsum));
  initial forever begin
    @(rc);
    nw = nw + 1;
  end
  initial begin
    wait (rl > 4.0);
    $display("  rl passed 4.0 at %0t", $time);
  end
  initial begin
    repeat (6) begin
      #1 go = go + 1;
      #1;
      $display("go=%0d ra=%h rb=%h rc=%h rl=%h rsum=%h nw=%0d nl=%0d", go, $realtobits(ra),
               $realtobits(rb), $realtobits(rc), $realtobits(rl), $realtobits(rsum), nw, nl);
    end
    $finish;
  end
endmodule
"#;

/// Combinational entries with real values compile with the same typing as
/// edge blocks (§6.12, §10.3, §9.2.2.2): continuous assignments and
/// `always_comb` blocks doing real arithmetic, real math, real comparisons,
/// conversions to `int`, `shortreal` and a narrow vector, stores of -0.0
/// and of NaN payloads, a chain of real comb entries, and an edge block and
/// `always @` readers of their outputs.
const COMB: &str = r#"`timescale 1ns/1ps
module top;
  real a = 0.0, b = 1.0, n1, n2;
  real s, p, q, m, chain1, chain2, z, nan_out;
  int  k, nz = 0, ns = 0, clk_n = 0;
  shortreal sr;
  logic [7:0] l8;
  logic clk = 0;
  assign s = a + b * 0.5;
  assign chain1 = s * s - 1.0;
  assign chain2 = chain1 > 0.0 ? $sqrt(chain1) : -chain1;
  always_comb begin
    p = $exp(-a) * b;
    if (p > 0.25) q = p - 0.25; else q = 0.25 - p;
    m = (a < b) ? a : b;
    k = p * 1000.0;
    sr = q / 3.0;
    l8 = m * 10.0;
    z = (k & 1) ? 0.0 : -0.0;
    nan_out = (a > 2.0) ? n1 : n2;
  end
  always @(z) nz = nz + 1;
  always @(s) ns = ns + 1;
  always @(posedge clk) clk_n = clk_n + (chain2 > 1.0);
  initial begin
    n1 = $bitstoreal(64'h7ff8_0000_0000_0001);
    n2 = $bitstoreal(64'h7ff8_0000_0000_0002);
    repeat (8) begin
      #1 a = a + 0.75;
      b = b * -1.5;
      #1 clk = 1;
      #1 clk = 0;
      $display("a=%h s=%h c=%h,%h p=%h q=%h m=%h k=%0d sr=%h l8=%0d z=%h nan=%h n=%0d,%0d,%0d", $realtobits(a),
               $realtobits(s), $realtobits(chain1), $realtobits(chain2), $realtobits(p), $realtobits(q),
               $realtobits(m), k, $shortrealtobits(sr), l8, $realtobits(z), $realtobits(nan_out), nz, ns,
               clk_n);
    end
    $finish;
  end
endmodule
"#;

#[test]
fn real_comb_entries_match_the_vm() {
    check(COMB, 3);
    // In a JIT build, the real comb entries compile too.
    let (_, log) = run(COMB, &[("XEZIM_JIT", "1"), ("XEZIM_JIT_VERBOSE", "1")]);
    let (_, off) = run(
        COMB,
        &[("XEZIM_JIT", "1"), ("XEZIM_JIT_REAL", "0"), ("XEZIM_JIT_VERBOSE", "1")],
    );
    let compiled = |log: &str| -> usize {
        log.lines()
            .find_map(|l| l.strip_prefix("[JIT] comb entries compiled "))
            .and_then(|rest| rest.split('/').next()?.parse().ok())
            .unwrap_or_else(|| panic!("no comb summary:\n{log}"))
    };
    if log.contains("[JIT] comb entries compiled") {
        assert!(compiled(&log) >= compiled(&off) + 4, "{log}\n{off}");
    }
}

#[test]
fn plain_real_store_order_matches_the_vm() {
    check(PLAIN_ORDER, 2);
}

#[test]
fn exact_update_block_matches_the_vm() {
    check(EXACT, 1);
}

#[test]
fn real_conversions_and_math_match_the_vm() {
    check(CONVERSIONS, 1);
}

#[test]
fn real_control_flow_time_reads_and_force_match_the_vm() {
    check(CONTROL, 2);
}

#[test]
fn delayed_write_uses_child_time_unit() {
    let output = check(
        r#"`timescale 1ns/100ps
module child(input bit go);
  real r;
  int d = 2, v = 0;
  always @(posedge go) begin
    r = $realtime;
    v <= #(d) 7;
  end
  always @(v) $display("v=%0d at %0t r=%g", v, $realtime, r);
endmodule
`timescale 1ps/1ps
module top;
  bit go = 0;
  child u(go);
  initial begin
    #1200 go = 1;
    #10 $display("early %0d", u.v);
    #1991 $display("late %0d", u.v);
    $finish;
  end
endmodule
"#,
        2,
    );
    assert!(output.contains("early 0\nv=7 at 3200 r=1.2\nlate 7"), "{output}");
}

#[test]
fn real_store_change_detection_matches_the_vm() {
    check(STORES, 7);
}

#[test]
fn real_nonblocking_assignments_match_the_vm() {
    check(NBA, 2);
}

#[test]
fn branches_on_a_real_constant_match_the_vm() {
    check(REAL_CONST_BRANCH, 1);
}

#[test]
fn narrowing_moves_of_a_real_match_the_vm() {
    check(NARROWING_MOVE, 1);
}

#[test]
fn real_power_matches_the_vm() {
    check(POWER, 1);
}

/// On-demand compilation (`XEZIM_JIT_HOT`): a block runs on the VM until its
/// wake budget is spent and switches to native code at the end of that time
/// slot. The output must not change at the switch, for an edge block with a
/// real nonblocking assignment and for a real comb entry (§6.12, §10.4.2,
/// §9.2.2.2). A block the gates refuse (a 128-bit vector) is queued once and
/// never tried again.
#[test]
fn on_demand_compilation_matches_the_vm() {
    let src = r#"`timescale 1ns/1ns
module top;
  logic clk = 0;
  int n = 0;
  real r = 0.0, rc;
  logic [127:0] wide = 0;
  always @(posedge clk) begin
    n <= n + 1;
    r <= r * 0.5 + 1.25;
  end
  always @(posedge clk) wide <= {wide[126:0], ~wide[127]};
  always_comb rc = r * 2.0 + n;
  initial begin
    repeat (12) begin
      #5 clk = 1;
      #5 clk = 0;
      $display("T %0d %0.6f %0.6f %h", n, r, rc, wide);
    end
    $finish;
  end
endmodule
"#;
    let (vm, _) = run(src, &[("XEZIM_JIT", "0")]);
    let vm = body(&vm);
    assert!(vm.contains("T 12 2.499390 16.998779 00000000000000000000000000000fff"), "{vm}");
    for hot in ["1", "3", "64"] {
        let (out, log) = run(
            src,
            &[
                ("XEZIM_JIT", "1"),
                ("XEZIM_JIT_EAGER", "0"),
                ("XEZIM_JIT_HOT", hot),
                ("XEZIM_JIT_VERBOSE", "1"),
            ],
        );
        assert_eq!(body(&out), vm, "XEZIM_JIT_HOT={hot} differs from the VM:\n{log}");
        assert!(!log.contains("compiled 1/2 edge blocks"), "{log}");
        // The last batch line carries the totals: blocks compiled, of
        // blocks queued.
        let last = log.lines().filter(|l| l.contains("hot blocks in")).last();
        if hot == "64" {
            assert!(last.is_none(), "no block wakes 64 times:\n{log}");
        } else {
            let last = last.unwrap_or_else(|| panic!("no batch:\n{log}"));
            // The edge block with the real NBA compiles and the 128-bit one
            // is refused. The real comb entry runs on the two-state executor
            // (real arithmetic lowers there), so it never reaches the queue.
            assert!(last.contains("(total 1 of 2 in "), "{log}");
        }
    }
}
