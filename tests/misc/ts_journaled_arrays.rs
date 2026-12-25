//! Arrays too large to save up front for a two-state bail (§7.4, §6.12):
//! a block that reads an array element and later stores into the same array
//! is re-run by the four-state VM after a bail, so the stores a partial
//! two-state run made must be undone first. Past a few hundred elements the
//! lowering journals each store (it saves the element it overwrites)
//! instead of saving the whole array at the top of the stream.
//!
//! The design is a bank of complex poles stepped by recursive convolution
//! (state arrays read and stored in loops, §12.7.1), a circular delay line
//! read and stored at run-time indices, an element stored at a constant
//! index after a run-time read of its array, and an integer histogram. A
//! few activations read past the delay line's end or read an x value, both
//! after the stores, so the two-state run bails and the VM re-runs the
//! activation from the restored arrays (§7.4.6, §6.8). The
//! output must match the four-state VM's line for line on the executor and
//! in native two-state code (`XEZIM_TS_JIT=1`), and a block whose loops run
//! long must become native code on demand without `XEZIM_TS_JIT_HOT`.

use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ps
module top;
  localparam int NP = 300;
  localparam int ND = 1024;
  real q_r [0:NP-1];
  real q_i [0:NP-1];
  real r_r [0:NP-1];
  real w_r [0:NP-1];
  real w_i [0:NP-1];
  real dly [0:ND-1];
  int hist [0:511];
  real u, y, acc, tmp, extra;
  int n = 0, k, j, cnt = 0;
  logic [7:0] xv;
  int tick = 0;

  initial begin : init
    int i;
    for (i = 0; i < NP; i = i + 1) begin
      q_r[i] = (0.9 + 0.0003 * i) * $cos(0.01 * (i + 1));
      q_i[i] = (0.9 + 0.0003 * i) * $sin(0.01 * (i + 1));
      r_r[i] = ((i & 1) ? -1.0 : 1.0) / (i + 1);
      w_r[i] = 0.0;
      w_i[i] = 0.0;
    end
    for (i = 0; i < ND; i = i + 1) dly[i] = 0.0;
    for (i = 0; i < 512; i = i + 1) hist[i] = i;
  end

  always @(tick) begin
    u = (((tick % 9) < 4) ? 1.0 : -0.5) + 0.25 * dly[(n - 5) & (ND - 1)];
    acc = 0.0;
    for (k = 0; k < NP; k = k + 1) acc = acc + r_r[k] * w_r[k];
    y = 0.5 * u + 0.01 * acc;
    for (k = 0; k < NP; k = k + 1) begin
      tmp = q_r[k] * w_r[k] - q_i[k] * w_i[k] + u;
      w_i[k] = q_r[k] * w_i[k] + q_i[k] * w_r[k];
      w_r[k] = tmp;
    end
    dly[n & (ND - 1)] = y;
    dly[3] = dly[3] + 0.125;
    j = (tick % 100 == 60) ? 5000 : (n & (ND - 1));
    extra = dly[j];
    hist[n & 511] = hist[(n + 7) & 511] + 1;
    if (xv == 8'd3) cnt = cnt + 1;
    n = n + 1;
  end

  initial begin
    #1;
    for (int c = 1; c <= 400; c++) begin
      xv = (c % 100 == 30) ? 8'bx : c[7:0];
      tick = c;
      #1;
      if (c % 20 == 0 || c < 4)
        $display("CHECK %0d %h %h %h %h %h %0d %0d %0d", c, $realtobits(y),
                 $realtobits(w_r[NP-1]), $realtobits(w_i[17]), $realtobits(dly[3]),
                 $realtobits(extra), hist[5], cnt, n);
    end
    $finish;
  end
endmodule
"#;

/// Run `SRC` with `env`; return (the CHECK lines, stdout and stderr).
fn run(env: &[(&str, &str)]) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_ts_journal_{}_{}",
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
        .filter(|l| l.starts_with("CHECK "))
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
fn journaled_array_stores_match_the_vm() {
    let (vm, _) = run(&[("XEZIM_TWO_STATE", "0")]);
    assert_eq!(vm.lines().count(), 23, "{vm}");
    let (exec, log) = run(&[]);
    assert_eq!(exec, vm, "two-state executor vs VM:\n{log}");
    // The pole block runs on the executor (one evaluation per activation
    // that did not bail), and its bails after the stores were exercised.
    assert!(counter(&log, "two_state_evals=") >= 350, "{log}");
    assert!(counter(&log, "run_abort=") > 0, "no abort after the stores:\n{log}");
    assert!(counter(&log, "x_read=") > 0, "no x read after the stores:\n{log}");
}

#[test]
fn journaled_array_stores_in_native_code_match_the_vm() {
    let (vm, _) = run(&[("XEZIM_TWO_STATE", "0")]);
    let modes: [&[(&str, &str)]; 3] = [
        &[("XEZIM_TS_JIT_HOT", "1")],
        &[("XEZIM_TS_JIT_HOT", "1"), ("XEZIM_TS_JIT_SHARE", "0")],
        // On demand: the loops' work makes the block hot long before its
        // activation count alone would.
        &[],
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
            counter(&log, "native_evals=") >= 100,
            "{mode:?}: the pole block did not run as native code:\n{log}"
        );
        assert!(
            counter(&log, "native_bails=") > 0,
            "{mode:?}: no bail exercised:\n{log}"
        );
    }
}
