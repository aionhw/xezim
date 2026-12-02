//! §6.21, #1649: a block local of an `always` procedure is static, so it
//! keeps its value from one activation to the next. A compiled block held
//! such a local only in a register, which starts from the declared default,
//! so a block whose static local could carry a value was left to the AST
//! interpreter whole (`static_block_local`). Such a local now lives in a
//! register loaded from the variable's storage after its declaration and
//! written back where the block ends, and a local that a void function's
//! output writes before it is read is a plain temporary again even after
//! other declarations and calls.
//!
//! The guard is `XEZIM_FALLBACK_SITES`: none of the blocks of the first
//! design falls back for a static local. The values (both designs) are the
//! reference simulator's; the second design keeps the shapes that stay with
//! the interpreter (a nonblocking write of the local, a `break` out of an
//! enclosing loop).

fn run(src: &str, env: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_static_block_cells_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write temporary design");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "tb", path.to_str().unwrap(), "--no-cache"])
        .env_remove("XEZIM_METHOD_CACHE");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "design failed:\n{text}");
    text
}

fn expect_lines(text: &str, want: &[&str]) {
    for w in want {
        assert!(text.lines().any(|l| l == *w), "missing {w:?} in\n{text}");
    }
}

const COMPILED: &str = r##"
module cnt_m #(parameter int ID = 0) (input logic clk, output int q);
  always_ff @(posedge clk) begin
    int s;
    s = s + 1 + ID;
    q <= s;
  end
endmodule
module tb;
  logic clk = 0;
  int q0, q1, r1, r2, r3, r4;
  logic [7:0] r7;
  int ticks;
  cnt_m #(0) u0(clk, q0);
  cnt_m #(10) u1(clk, q1);
  always @(posedge clk) begin : nb
    int c;
    c = c + 2;
    r1 <= c;
  end
  always @(posedge clk) begin : db
    int s;
    s = s + 1;
    if (s > 2) disable db;
    s = s + 10;
    r2 <= s;
  end
  always @(posedge clk) begin
    int tot;
    tot = 0;
    for (int i = 0; i < 3; i++) begin
      int acc;
      acc = acc + i;
      tot = tot + acc;
    end
    r3 <= tot;
  end
  always @(posedge clk) begin
    logic [7:0] x;
    x = x + 1;
    r7 <= x;
  end
  function automatic void split(input int v, output int lo, output int hi);
    lo = v & 15;
    hi = v >> 4;
  endfunction
  always @(posedge clk) begin
    int l, h;
    int sig;
    split(ticks * 17, l, h);
    sig = sig + l + h;
    r4 <= sig;
  end
  initial begin
    repeat (5) begin
      #5 clk = 1; #5 clk = 0; ticks++;
      $display("T q0=%0d q1=%0d r1=%0d nb.c=%0d r2=%0d db.s=%0d r3=%0d r7=%0d r4=%0d",
               q0, q1, r1, nb.c, r2, db.s, r3, r7, r4);
    end
    $finish;
  end
endmodule
"##;

const INTERPRETED: &str = r##"
module tb;
  logic clk = 0;
  int r5, r6;
  always @(posedge clk) begin
    int n;
    n <= n + 3;
    r5 <= n;
  end
  always @(posedge clk) begin
    int m;
    for (int i = 0; i < 4; i++) begin
      int w;
      w = w + 1;
      m = m + w;
      if (i == 1) break;
    end
    r6 <= m;
  end
  initial begin
    repeat (5) begin
      #5 clk = 1; #5 clk = 0;
      $display("U r5=%0d r6=%0d", r5, r6);
    end
    $finish;
  end
endmodule
"##;

#[test]
fn static_block_locals_compile_and_keep_their_values() {
    let want = [
        "T q0=1 q1=11 r1=2 nb.c=2 r2=11 db.s=11 r3=4 r7=x r4=0",
        "T q0=2 q1=22 r1=4 nb.c=4 r2=11 db.s=12 r3=13 r7=x r4=2",
        "T q0=3 q1=33 r1=6 nb.c=6 r2=11 db.s=13 r3=22 r7=x r4=6",
        "T q0=4 q1=44 r1=8 nb.c=8 r2=11 db.s=14 r3=31 r7=x r4=12",
        "T q0=5 q1=55 r1=10 nb.c=10 r2=11 db.s=15 r3=40 r7=x r4=20",
    ];
    let text = run(COMPILED, &[("XEZIM_FALLBACK_SITES", "1")]);
    expect_lines(&text, &want);
    assert!(
        !text.contains("reason=static_block_local"),
        "a static block local still falls back:\n{text}"
    );
    // The interpreted methods and the AST path agree.
    expect_lines(&run(COMPILED, &[("XEZIM_COMPILE_METHODS", "0")]), &want);
}

#[test]
fn static_block_locals_the_compiler_leaves_alone() {
    let text = run(INTERPRETED, &[]);
    expect_lines(
        &text,
        &[
            "U r5=0 r6=3",
            "U r5=3 r6=10",
            "U r5=6 r6=21",
            "U r5=9 r6=36",
            "U r5=12 r6=55",
        ],
    );
}
