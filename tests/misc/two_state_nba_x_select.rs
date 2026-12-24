//! A nonblocking assignment of an x or z constant to a bit or part select
//! in a clocked block stores the x and z bits (§10.4.2, §11.5.1). The
//! two-state lowering stored the value plane alone, so `u[6] <= 1'bx` wrote
//! 0 whenever the block ran on the two-state executor. Each form is checked
//! with two-state islands on and off against the output of Icarus Verilog
//! 13.0, partly unknown hex digits (`X`, `Z`) included: constant bit and part
//! selects, a mixed constant, a struct member, run-time selects, an array
//! element and a bit of one, and part selects of 128-bit variables.

use std::process::Command;

fn run(src: &str, two_state: bool) -> String {
    // Unique per call: these tests run as parallel threads of one process.
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_tsnbax_{}_{}_{}",
        u8::from(two_state),
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args([
        "--simulate",
        "-s",
        "tb_shape",
        path.to_str().unwrap(),
        "--no-cache",
    ]);
    cmd.env_remove("XEZIM_JIT");
    cmd.env_remove("XEZIM_AOT");
    if !two_state {
        cmd.env("XEZIM_TWO_STATE", "0");
    }
    let out = cmd.output().expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
    text
}

const SRC: &str = r#"module tb_shape;
  typedef struct packed { logic [3:0] f; logic [3:0] g; } pair_t;
  reg clk = 0; always #5 clk = ~clk;
  reg [3:0] cnt = 0;
  reg [2:0] i = 3'd2;
  reg [1:0] j = 2'd1;
  reg [7:0] u = 0, r = 0, m = 0, y = 0, z = 0;
  reg [7:0] mem [0:3];
  pair_t s = 0;
  reg [127:0] w = 0, v = 0, w2 = 0, v2 = 0;
  initial begin mem[0] = 0; mem[1] = 0; mem[2] = 0; mem[3] = 0; end
  always @(posedge clk) begin
    cnt <= cnt + 1;
    case (cnt)
      1: u[6] <= 1'bx;
      3: u[6] <= 1'b0;
    endcase
  end
  always @(posedge clk) if (cnt == 1) r[5:2] <= 4'bx; else if (cnt == 3) r <= 0;
  always @(posedge clk) if (cnt == 1) m[7:4] <= 4'b1x0z; else if (cnt == 3) m <= 0;
  always @(posedge clk) if (cnt == 1) y[i] <= 1'bx; else if (cnt == 3) y <= 0;
  always @(posedge clk) if (cnt == 1) z[i +: 4] <= 'x; else if (cnt == 3) z <= 0;
  always @(posedge clk) if (cnt == 1) mem[j] <= 8'bz; else if (cnt == 3) mem[j] <= 0;
  always @(posedge clk) if (cnt == 1) mem[2][3] <= 1'bx; else if (cnt == 3) mem[2] <= 0;
  always @(posedge clk) if (cnt == 1) s.f <= 4'b1x0z; else if (cnt == 3) s <= 0;
  always @(posedge clk) if (cnt == 1) w[100:97] <= 4'bx; else if (cnt == 3) w <= 0;
  always @(posedge clk) if (cnt == 1) v[127:64] <= 64'bz; else if (cnt == 2) v[i*8 +: 8] <= 8'bx; else if (cnt == 3) v <= 0;
  always @(posedge clk) if (cnt == 1) w2[100:97] <= 4'bx; else if (cnt == 3) w2[100:97] <= 4'h0;
  always @(posedge clk) if (cnt == 1) v2[127:66] <= 62'bz; else if (cnt == 3) v2[127:66] <= 62'h0;
  always @(negedge clk) begin
    $display("%0d u=%b r=%b m=%b y=%b z=%b mem1=%b mem2=%b s=%b w=%h v=%h w2=%h v2=%h",
             cnt, u, r, m, y, z, mem[1], mem[2], s, w, v, w2, v2);
    if (cnt == 4) $finish;
  end
endmodule
"#;

const WANT: &str = "1 u=00000000 r=00000000 m=00000000 y=00000000 z=00000000 mem1=00000000 mem2=00000000 s=00000000 w=00000000000000000000000000000000 v=00000000000000000000000000000000 w2=00000000000000000000000000000000 v2=00000000000000000000000000000000\n\
2 u=0x000000 r=00xxxx00 m=1x0z0000 y=00000x00 z=00xxxx00 mem1=zzzzzzzz mem2=0000x000 s=1x0z0000 w=000000XX000000000000000000000000 v=zzzzzzzzzzzzzzzz0000000000000000 w2=000000XX000000000000000000000000 v2=zzzzzzzzzzzzzzzZ0000000000000000\n\
3 u=0x000000 r=00xxxx00 m=1x0z0000 y=00000x00 z=00xxxx00 mem1=zzzzzzzz mem2=0000x000 s=1x0z0000 w=000000XX000000000000000000000000 v=zzzzzzzzzzzzzzzz0000000000xx0000 w2=000000XX000000000000000000000000 v2=zzzzzzzzzzzzzzzZ0000000000000000\n\
4 u=00000000 r=00000000 m=00000000 y=00000000 z=00000000 mem1=00000000 mem2=00000000 s=00000000 w=00000000000000000000000000000000 v=00000000000000000000000000000000 w2=00000000000000000000000000000000 v2=00000000000000000000000000000000";

#[test]
fn nba_x_constant_to_select_keeps_x() {
    let want: Vec<&str> = WANT.lines().collect();
    for two_state in [true, false] {
        let out = run(SRC, two_state);
        let got: Vec<&str> = out
            .lines()
            .filter(|l| l.starts_with(|c: char| c.is_ascii_digit()))
            .collect();
        assert_eq!(got, want, "two_state={two_state}:\n{out}");
    }
}
