//! §11.4.10, §11.8.1: a signed select through an unpacked array element and a
//! packed-array struct member must keep its source width in the JIT register
//! metadata. `$signed(...)` then sign-extends the 4-bit source before an
//! arithmetic right shift; without that width the native `Resize` cannot
//! choose the source sign bit and zero-extends it instead.

use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ns
module top;
  typedef struct packed { logic [1:0][3:0] m; } el_t;
  logic clk = 0;
  el_t u [2];
  logic k = 1;
  logic [2:0] sh = 0;
  logic [12:0] shift, plain, invert;
  int bad = 0;

  always_ff @(posedge clk) shift <= $signed(u[1].m[k]) >>> sh;
  always_ff @(posedge clk) plain <= $signed(u[1].m[k]);
  always_comb invert = $signed(~u[k].m[k]);

  initial begin
    u[0] = 0;
    for (int i = 0; i < 200; i++) begin
      u[1] = i[0] ? 8'hf0 : 8'h80;
      #1 clk = 1;
      #1 clk = 0;
      if (shift !== (i[0] ? 13'h1fff : 13'h1ff8)) bad++;
    end
    $display("shift %h plain %h invert %h, %0d of 200 shifts wrong", shift, plain, invert, bad);
    $finish;
  end
endmodule
"#;

fn run(env: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_jit_signed_select_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, SRC).expect("write design");

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache"]).arg(&path);
    for var in ["XEZIM_JIT", "XEZIM_JIT_EAGER", "XEZIM_JIT_HOT", "XEZIM_JIT_VERBOSE"] {
        cmd.env_remove(var);
    }
    for (key, value) in env {
        cmd.env(key, value);
    }

    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "simulation failed:\n{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));

    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| {
            !line.starts_with("===")
                && !line.starts_with("git ")
                && !line.starts_with("Simulation finished")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn jit_signed_array_member_select_matches_vm() {
    let vm = run(&[("XEZIM_JIT", "0")]);
    let native = run(&[("XEZIM_JIT", "1"), ("XEZIM_JIT_EAGER", "1")]);

    assert_eq!(native, vm, "native JIT differs from the interpreter VM");
    assert_eq!(vm, "shift 1fff plain 1fff invert 0000, 0 of 200 shifts wrong");
}
