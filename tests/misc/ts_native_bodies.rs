//! Native two-state bodies (`XEZIM_TS_JIT=1`, a `--features jit` build):
//! the streams the two-state executor runs, compiled to machine code. The
//! output must match the executor's and the four-state VM's line for line,
//! with bodies compiled on the first activation (`XEZIM_TS_JIT_HOT=1`), on
//! demand later, with sharing off (`XEZIM_TS_JIT_SHARE=0`), and beside the
//! four-state JIT (`XEZIM_JIT=1`).
//!
//! The design covers what reaches two-state code since real arrays and
//! loops lower there (§6.12, §7.4, §12.7): an exact modal update of a small
//! linear network over unpacked real arrays indexed by loop variables, with
//! an inlined function calling `$exp` (§13.4, §20.8.2), in three instances
//! of one module (one shared body, parameters from the map); signed
//! division and remainder of negative values (§11.4.2), with a zero divisor
//! that leaves an evaluation to the VM; an `integer` local's x start value
//! in a binary search over a real table (§6.8); a delayed nonblocking
//! assignment beside a plain one on the other path, with a zero delay that
//! must abort (§9.4.5, §10.4.2); an error report reading locals on a path
//! taken once; a combinational block with a case and a loop; a `shortreal`
//! store (§6.12); and x reads before the first initialisation (§6.8).

use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ps
module node #(parameter int NC = 4, parameter real G = 1.0) (input real u, input int tick);
  real lam [0:NC-1];
  real vm [0:NC-1][0:NC-1];
  real x [0:NC-1];
  real q [0:NC-1];
  real acc, z, v, t_last;
  int i, k, n;
  function automatic real phi1(input real zz);
    if (zz > -1.0e-6 && zz < 1.0e-6) return 1.0 + 0.5 * zz;
    return ($exp(zz) - 1.0) / zz;
  endfunction
  initial begin
    for (k = 0; k < NC; k = k + 1) begin
      lam[k] = -0.3 * G * (k + 1);
      x[k] = 0.0;
      q[k] = 0.0;
      for (i = 0; i < NC; i = i + 1) vm[k][i] = ((k + i) % 2 == 0) ? 0.5 : -0.5;
    end
    t_last = 0.0;
    n = 0;
  end
  always @(tick) begin
    z = $realtime - t_last;
    t_last = $realtime;
    for (k = 0; k < NC; k = k + 1) begin
      acc = 0.0;
      for (i = 0; i < NC; i = i + 1) acc = acc + vm[k][i] * x[i];
      q[k] = $exp(lam[k] * z) * acc + z * phi1(lam[k] * z) * u * G;
    end
    v = 0.0;
    for (i = 0; i < NC; i = i + 1) begin
      acc = 0.0;
      for (k = 0; k < NC; k = k + 1) acc = acc + vm[i][k] * q[k];
      x[i] = acc;
      v = v + acc;
    end
    n = n + 1;
  end
endmodule

module top;
  real u = 0.0;
  int tick = 0;
  node #(.G(1.0)) n0 (.u(u), .tick(tick));
  node #(.G(2.5)) n1 (.u(u), .tick(tick));
  node #(.G(0.5)) n2 (.u(u), .tick(tick));

  // Signed division and remainder; a zero divisor every 13th tick.
  int a = -7, b = 3, qd, rm;
  logic [7:0] xs;
  always @(tick) begin
    b = (tick % 13 == 0) ? 0 : (tick % 5) - 2;
    if (b == 0) b = 1;
    qd = a / b;
    rm = a % b;
    a = a * 3 + qd - rm;
    if (a > 100000 || a < -100000) a = a / 1000;
    if (tick % 13 == 0) qd = qd / (tick - tick);
    xs = xs + 8'd1;
  end

  // A binary search with `integer` locals over a real table.
  real tab [0:31];
  real look, found;
  function automatic real lookup(input real v);
    integer lo, hi, mid;
    lo = 0; hi = 31;
    while (hi - lo > 1) begin
      mid = (lo + hi) / 2;
      if (v < tab[mid]) hi = mid; else lo = mid;
    end
    return tab[lo] + 0.25 * (v - tab[lo]);
  endfunction
  initial for (int j = 0; j < 32; j++) tab[j] = j * 0.75;
  always @(tick) begin
    look = (tick % 40) * 0.6;
    found = lookup(look);
  end

  // A delayed publish beside a plain one; the delay is zero every 7th tick.
  real dly;
  int pub_seq = 0, pub_tok = 0, landed = 0;
  int wake = 0;
  always @(tick) begin
    pub_seq = pub_seq + 1;
    dly = (tick % 7 == 0) ? 0.0 : 0.25;
    if (dly > 0.0) pub_tok <= #(dly) pub_seq;
    else pub_tok <= pub_seq;
    if (tick == 37) begin : report
      real val;
      val = dly + 1.0;
      if (val < 0.0) $error("negative delay %g", val);
    end
  end
  always @(pub_tok) landed = landed + pub_tok;

  // A combinational block with a case and a loop.
  logic [3:0] sel;
  int cv;
  always_comb begin
    cv = 0;
    case (sel)
      4'd0: cv = 3;
      4'd1: for (int j = 0; j < 4; j++) cv = cv + j;
      4'd5: cv = -9;
      default: cv = sel * 2;
    endcase
  end

  shortreal sr;
  always @(tick) sr = sr + 0.1;

  initial begin
    sr = 0.0;
    #1;
    for (int c = 1; c <= 120; c++) begin
      u = (c % 20 < 10) ? 1.0 : 0.0;
      sel = c[3:0];
      tick = c;
      #1;
      if (c % 10 == 0 || c < 4)
        $display("CHECK %0d %h %h %h %0d %0d %0d %h %h %0d %0d %0d %h %0d", c,
                 $realtobits(n0.v), $realtobits(n1.x[2]), $realtobits(n2.q[3]),
                 n0.n, qd, rm, $realtobits(found), xs, pub_tok, landed, cv,
                 $shortrealtobits(sr), a);
    end
    $finish;
  end
endmodule
"#;

/// Run `SRC` with `env`; return (the CHECK lines, stdout and stderr).
fn run(env: &[(&str, &str)]) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_ts_native_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, SRC).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"])
        .arg(&path)
        .env("XEZIM_PROFILE_TIMING", "1");
    for v in [
        "XEZIM_JIT",
        "XEZIM_JIT_EAGER",
        "XEZIM_JIT_HOT",
        "XEZIM_JIT_VERBOSE",
        "XEZIM_AOT",
        "XEZIM_TWO_STATE",
        "XEZIM_TS_JIT",
        "XEZIM_TS_JIT_HOT",
        "XEZIM_TS_JIT_SHARE",
    ] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let checks = text
        .lines()
        .filter(|l| l.starts_with("CHECK ") || l.contains("negative delay"))
        .collect::<Vec<_>>()
        .join("\n");
    (checks, text)
}

fn counter(text: &str, key: &str) -> u64 {
    text.split(key)
        .nth(1)
        .and_then(|t| t.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

#[test]
fn native_two_state_bodies_match_the_executor_and_the_vm() {
    let (vm, _) = run(&[("XEZIM_TWO_STATE", "0")]);
    assert!(vm.lines().count() >= 15, "{vm}");
    let (exec, log) = run(&[]);
    assert_eq!(exec, vm, "two-state executor vs VM:\n{log}");
    assert!(counter(&log, "two_state_evals=") > 0, "{log}");
    let modes: [&[(&str, &str)]; 4] = [
        &[("XEZIM_TS_JIT_HOT", "1")],
        &[("XEZIM_TS_JIT_HOT", "1"), ("XEZIM_TS_JIT_SHARE", "0")],
        &[("XEZIM_TS_JIT_HOT", "3")],
        &[
            ("XEZIM_TS_JIT_HOT", "1"),
            ("XEZIM_JIT", "1"),
            ("XEZIM_JIT_HOT", "1"),
        ],
    ];
    for mode in modes {
        let mut env = vec![("XEZIM_TS_JIT", "1")];
        env.extend_from_slice(mode);
        let (out, log) = run(&env);
        assert_eq!(out, vm, "{mode:?} differs from the VM:\n{log}");
        if !cfg!(feature = "jit") {
            continue;
        }
        assert!(
            counter(&log, "native_evals=") > 0,
            "{mode:?}: no native body ran:\n{log}"
        );
        // The zero divisor and the zero delay leave evaluations to the
        // executor and the VM.
        assert!(
            counter(&log, "native_bails=") > 0,
            "{mode:?}: no bail exercised:\n{log}"
        );
    }
}
