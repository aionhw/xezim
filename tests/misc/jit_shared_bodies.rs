//! Native code shared between edge blocks of the same shape (`XEZIM_JIT=1`,
//! a `--features jit` build). Instances of one module compile to one body
//! that reads the operands differing between them (signal ids, constants
//! from parameters) from a per-block map. The output must match the VM line
//! for line: under eager compilation, under on-demand compilation where
//! some blocks become hot later and reuse or extend a body built earlier,
//! and with sharing turned off (`XEZIM_JIT_SHARE=0`).
//!
//! The design covers four-state values (an uninitialised operand keeps its
//! result x, §6.8), a dense unpacked array indexed at run time (§7.4), a
//! two-state `int` (§6.11), a negative parameter, two widths of the same
//! module (two shapes), a constant non-blocking assignment that differs per
//! instance, and blocks of one shape that wake first at different times.

use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ns
module unit #(parameter int SEED = 1, parameter int W = 16) (input logic clk, input logic en);
  logic [W-1:0] cnt = W'(SEED), lfsr = W'(SEED * 7 + 1), acc = '0, xo;
  logic [W-1:0] u;
  logic [7:0] mem [0:3] = '{8'd1, 8'd2, 8'd3, 8'd4};
  logic [1:0] st = 2'd0;
  int k = 0, kstep = SEED;
  logic [W-1:0] step = W'(SEED);
  logic [7:0] mstep = 8'(SEED * 3);
  logic gclk;
  assign gclk = clk & 1'b1;
  always @(posedge gclk) begin
    if (en) begin
      cnt <= cnt + step;
      lfsr <= {lfsr[W-2:0], lfsr[W-1] ^ lfsr[1]};
      mem[st] <= mem[st] + mstep;
      st <= st + 2'd1;
      k <= k - kstep;
      acc <= acc ^ cnt ^ W'({mem[st], mem[st + 2'd1]});
      xo <= u + cnt;
    end else begin
      cnt <= W'(SEED * 11);
      lfsr <= lfsr ^ SEED[W-1:0];
    end
  end
endmodule
module solo #(parameter int SEED = 1) (input logic clk);
  logic [11:0] v = 12'(SEED), k5 = 12'(SEED * 5);
  logic gclk;
  assign gclk = clk & 1'b1;
  always @(posedge gclk) v <= (v == 12'd0) ? 12'(SEED) : {v[10:0], v[11]} ^ k5;
endmodule
module top;
  logic clk = 0, clk2 = 0, en = 0;
  unit #(.SEED(1)) u0 (.clk(clk), .en(en));
  unit #(.SEED(2)) u1 (.clk(clk), .en(en));
  unit #(.SEED(3)) u2 (.clk(clk), .en(1'b1));
  unit #(.SEED(-4)) u3 (.clk(clk), .en(en));
  unit #(.SEED(5), .W(8)) u4 (.clk(clk), .en(en));
  unit #(.SEED(6), .W(8)) u5 (.clk(clk), .en(en));
  unit #(.SEED(7)) u6 (.clk(clk2), .en(en));
  unit #(.SEED(1)) u7 (.clk(clk2), .en(en));
  solo #(.SEED(9)) s0 (.clk(clk));
  solo #(.SEED(10)) s1 (.clk(clk2));
  initial begin
    for (int c = 0; c < 40; c++) begin
      if (c == 3) en = 1;
      if (c == 30) en = 0;
      #5 clk = 1; if (c >= 12) clk2 = 1;
      #5 clk = 0; clk2 = 0;
      $display("C%0d %h %h %h %h %h %h %h %h %0d %h %h", c, u0.acc, u1.acc, u2.acc, u3.acc,
               u4.acc, u5.acc, u6.acc, u7.acc, u3.k, s0.v, s1.v);
      $display("D%0d %h %h %h %h %h %h", c, u0.xo, u6.cnt, u4.mem[1], u3.lfsr, u7.mem[2], u2.st);
    end
    $finish;
  end
endmodule
"#;

/// Run `SRC` with `env`; return (stdout without the banner, stderr).
fn run(env: &[(&str, &str)]) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_jit_shared_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, SRC).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"]).arg(&path);
    for v in [
        "XEZIM_JIT",
        "XEZIM_JIT_EAGER",
        "XEZIM_JIT_HOT",
        "XEZIM_JIT_SHARE",
        "XEZIM_JIT_VERBOSE",
        "XEZIM_AOT",
        "XEZIM_TS_JIT",
    ] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "simulation failed:\n{stdout}\n{stderr}");
    let body = stdout
        .lines()
        .filter(|l| !l.starts_with("===") && !l.starts_with("git "))
        .collect::<Vec<_>>()
        .join("\n");
    (body, stderr)
}

#[test]
fn shared_native_bodies_match_the_vm() {
    let (vm, _) = run(&[("XEZIM_JIT", "0")]);
    assert!(vm.contains("C39 061b 0c31 040e 7f55 0b 69 031c 0b16 108 13b 1ae"), "{vm}");
    assert!(vm.contains("D39 xxxx 004d 6b 5ddd 0f 0"), "{vm}");
    let modes: [&[(&str, &str)]; 5] = [
        &[("XEZIM_JIT_EAGER", "1")],
        &[("XEZIM_JIT_EAGER", "1"), ("XEZIM_JIT_SHARE", "0")],
        &[("XEZIM_JIT_HOT", "1")],
        &[("XEZIM_JIT_HOT", "2")],
        &[("XEZIM_JIT_HOT", "5")],
    ];
    for mode in modes {
        let mut env = vec![("XEZIM_JIT", "1"), ("XEZIM_JIT_VERBOSE", "1")];
        env.extend_from_slice(mode);
        let (out, log) = run(&env);
        assert_eq!(out, vm, "{mode:?} differs from the VM:\n{log}");
        let jit_built = cfg!(feature = "jit");
        if !jit_built {
            continue;
        }
        if mode.contains(&("XEZIM_JIT_SHARE", "0")) {
            assert!(log.contains("compiled 10/10 edge blocks"), "{log}");
            assert!(log.contains("0 blocks share 0 bodies"), "{log}");
        } else if mode.contains(&("XEZIM_JIT_EAGER", "1")) {
            // u0, u1, u3, u6 and u7 (W=16), u4 and u5 (W=8), s0 and s1.
            // u2, whose enable is a constant, has a shape of its own.
            assert!(log.contains("compiled 10/10 edge blocks"), "{log}");
            assert!(log.contains("9 blocks share 3 bodies"), "{log}");
        } else {
            // The clk2 blocks wake first at cycle 12: u6 and u7 reuse the
            // W=16 body built for u0, u1 and u3; s1 gets a new body for
            // s0's shape (s0 itself compiled alone, before s1 woke).
            let last = log.lines().filter(|l| l.contains("hot blocks in")).last();
            let last = last.unwrap_or_else(|| panic!("no batch:\n{log}"));
            assert!(last.contains("(total 10 of 10 in "), "{log}");
            assert!(last.contains("8 blocks share 3 bodies"), "{log}");
        }
    }
}
