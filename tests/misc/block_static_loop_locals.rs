//! IEEE 1800-2023 §6.21: a variable declared in an `initial` or `always`
//! block without `automatic` is static. A loop of the block that uses one
//! runs compiled as the same loop does on a module variable, and the
//! variable keeps what the loop wrote (chuanseng-ng/xezim#20).

use std::process::Command;

/// Run `src` (top `top`) with `defines`, returning stdout and stderr.
fn run(src: &str, tag: &str, defines: &[&str]) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("xezim_bsll_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", "--no-cache"])
        .args(defines)
        .arg(&path)
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        out.status.success(),
        "simulation failed:\n{stdout}\n{stderr}"
    );
    (stdout, stderr)
}

fn checks(stdout: &str) -> Vec<&str> {
    stdout.lines().filter(|l| l.starts_with("CHECK ")).collect()
}

/// Whether every process loop the run reports compiled.
fn all_compiled(stderr: &str) -> bool {
    let loops: Vec<&str> = stderr
        .lines()
        .filter(|l| l.starts_with("[PROC-LOOP]") && l.contains("compiled="))
        .collect();
    !loops.is_empty() && loops.iter().all(|l| l.contains("compiled=true"))
}

const LFSR: &str = r#"module top;
  localparam int N = 20000;
  function automatic logic [31:0] lfsr32(input logic [31:0] s);
    lfsr32 = {s[30:0], s[31] ^ s[21] ^ s[1] ^ s[0]};
  endfunction
  logic [63:0] csum = 64'd0;
`ifndef LOCAL
  logic [31:0] rnd;
`endif
  initial begin
`ifdef LOCAL
    logic [31:0] rnd;
`endif
    rnd = 32'h0BAD_F00D;
    for (int k = 0; k < N; k++) begin
      rnd  = lfsr32(rnd);
      csum = csum + {32'd0, rnd};
    end
    $display("CHECK %h %h", csum, rnd);
    $finish;
  end
endmodule
"#;

#[test]
fn a_block_local_loop_compiles_as_a_module_variable_one_does() {
    let (module_out, module_err) = run(LFSR, "module", &[]);
    let (local_out, local_err) = run(LFSR, "local", &["-DLOCAL"]);
    assert_eq!(checks(&local_out), checks(&module_out));
    assert_eq!(checks(&local_out).len(), 1, "{local_out}");
    assert!(all_compiled(&module_err), "{module_err}");
    assert!(all_compiled(&local_err), "{local_err}");
}

#[test]
fn the_block_reads_what_its_loops_wrote() {
    let src = r#"module top;
  initial begin
    int acc;
    logic [7:0] b;
    static int base = 5;
    acc = -3;
    b = 8'd250;
    for (int k = 0; k < 10; k++) begin
      acc = acc + k - base;
      b = b + 1;
    end
    $display("CHECK acc=%0d b=%0d", acc, b);
    for (int k = 0; k < 3; k++) acc = acc * 2;
    $display("CHECK acc=%0d", acc);
  end
endmodule
"#;
    let (out, err) = run(src, "reads", &[]);
    assert_eq!(checks(&out), ["CHECK acc=-8 b=4", "CHECK acc=-64"], "{err}");
    assert!(all_compiled(&err), "{err}");
}

/// §6.21: the static variable of an `always` block keeps its value from
/// one activation to the next.
#[test]
fn an_always_block_local_carries_across_activations() {
    let src = r#"module top;
  logic clk = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    int unsigned cnt;
    for (int k = 0; k < 4; k++) cnt = cnt + 1;
    if (cnt >= 12) begin
      $display("CHECK cnt=%0d t=%0t", cnt, $time);
      $finish;
    end
  end
endmodule
"#;
    let (out, err) = run(src, "always", &[]);
    assert_eq!(checks(&out), ["CHECK cnt=12 t=25"], "{err}");
}

/// A loop that disables the block around it leaves the block before the
/// loop's end; the variable still holds what the loop wrote.
#[test]
fn a_loop_that_disables_its_block_keeps_the_value() {
    let src = r#"module top;
  initial begin : blk
    int v;
    v = 1;
    for (int k = 0; k < 5; k++) begin
      v = v * 3;
      if (k == 2) disable blk;
    end
  end
  initial #1 $display("CHECK v=%0d", blk.v);
endmodule
"#;
    let (out, err) = run(src, "disable", &[]);
    assert_eq!(checks(&out), ["CHECK v=27"], "{err}");
}
