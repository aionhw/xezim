//! §10.6.1, §10.6.2: a `release` or `deassign` in compiled code while no
//! `force` and no procedural continuous `assign` is active anywhere returns
//! without entering the interpreter. Compiled code hands each one to the
//! interpreter (`StmtFallback`), whose set-up cost more than the release's
//! own test that there is nothing to lift (`skip_idle_release`); the
//! statement is now skipped before that set-up, so it no longer counts on
//! the `fallbacks=` line of `[PROF] edge_detect`. `[PROF] release_noop_skips`
//! counts it as before.
//!
//! The design releases, at every clock, a variable, a constant part of a
//! net, an element of an array, a procedural assign target, a net and a bit
//! of a net with a run-time index, mostly while nothing is overridden. In
//! between: a force that the clocked release lifts, then idle releases
//! again; a forced bit whose index changes before the clocked release, which
//! then lifts another bit; an `assign` that the clocked `deassign` lifts; a
//! forced element whose index changes before its release and back; a force
//! and a release in the same time step; and a force in one process that
//! another process, woken by it, releases in the same time step. The values
//! are the ones Icarus 13 prints for the design with constant indices in
//! place of the run-time ones and without the forced element (it forces no
//! run-time select and no array word), and the run prints the same lines in
//! each engine mode.
//!
//! The second design's clocked blocks are ones the 2-state engine runs (a
//! byte and a 100-bit variable), each releasing its idle variable at every
//! clock, with a force of both that the clocked releases lift; a waiting
//! process releases a variable another process forced. Its values are the
//! ones Icarus 13 prints.
//!
//! The third design has the releases under an `if` and in a loop, which the
//! 2-state engine runs in its executor for control flow. Icarus 13 and
//! Verilator 5.046 print its values.
use std::process::Command;

const DESIGN: &str = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cyc = 0;
  logic [7:0] v = 0, pa = 0, src = 8'h5a, src2 = 0, y = 0;
  logic [3:0] mem [0:3];
  wire [7:0] net = src;
  wire [7:0] wn = src2;
  int i = 5, j = 0, yrel = 0;
  initial for (int k = 0; k < 4; k++) mem[k] = 4'(k);
  // Releases at every clock, idle but where noted: a variable, a constant
  // part of a net, an element, a procedural assign target, a net, a bit
  // with a run-time index.
  always @(posedge clk) begin
    cyc <= cyc + 1;
    v <= v + 8'd1;
    src2 <= src2 + 8'd3;
    mem[cyc % 4] <= 4'(cyc);
    pa <= pa + 8'd2;
    src <= src + 8'd1;
    y <= y + 8'd5;
    release v;
    release wn[3:0];
    release mem[j];
    deassign pa;
    release net;
    release wn[i];
    if (cyc == 7) force y = 8'haa;
  end
  // Releases y at each change: idle, but for the change the force above
  // makes, which this process releases in the same time step.
  always @(y) begin
    release y;
    yrel = yrel + 1;
  end
  always @(negedge clk)
    $display("T|%0t v=%h wn=%h m=%h%h%h%h pa=%h net=%h y=%h yrel=%0d", $time, v, wn,
             mem[0], mem[1], mem[2], mem[3], pa, net, y, yrel);
  initial begin
    #22 force v = 8'hf0;          // released by the clock at 25
    #10 force wn[i] = 1'b1;       // 32: bit 5
    i = 6;                        // the clock now releases bit 6
    #20 release wn[5];            // 52
    assign pa = 8'h33;            // deassigned by the clock at 55
    #10 force net = 8'h11;        // 62, released at 65
    #10 force mem[0] = 4'hc;      // 72
    j = 3;                        // the clock releases mem[3]
    #10 j = 0;                    // 82, released at 85
    #10 force wn[3:0] = 4'h0;     // 92: force and release in one time step
    release wn[3:0];
    force v = 8'h77;
    #0 release v;
    $display("T|%0t same-step v=%h wn=%h", $time, v, wn);
    #20 $finish;
  end
endmodule
"#;

const TWO_STATE_DESIGN: &str = r#"
module top;
  bit clk = 0;
  bit [7:0] v = 8'h10, w = 8'h40, cnt = 0;
  bit [3:0] k = 0;
  bit [99:0] big = 100'h1;
  int n = 0;
  // An edge block the 2-state engine runs: a release of an idle variable.
  always @(posedge clk) begin
    release v;
    v = v + 1;
    cnt <= cnt + 8'd3;
    n <= n + 1;
  end
  // The same with a variable wider than 64 bits.
  always @(posedge clk) begin
    release big;
    big = big + {36'h1, 64'h5};
  end
  // A process that waits inside its body.
  initial forever begin
    @(posedge clk);
    release w;
    w = w + 2;
    @(negedge clk);
    #1 k = k + 1;
  end
  initial begin
    repeat (12) begin #5 clk = 1; #5 clk = 0; end
    #1 force v = 8'h77;
    force w = 8'h99;
    force big = 100'h3;
    #10 release v;
    release big;
    repeat (2) begin #5 clk = 1; #5 clk = 0; end
    release w;
    repeat (2) begin #5 clk = 1; #5 clk = 0; end
    #1 $finish;
  end
  always @(negedge clk) $display("T|%0t v=%h w=%h big=%h cnt=%h k=%h n=%0d", $time, v, w, big, cnt, k, n);
endmodule
"#;

const CONTROL_FLOW_DESIGN: &str = r#"
module top;
  bit clk = 0;
  bit [7:0] v = 8'h10, w = 8'h40, sum = 0;
  bit [1:0] k = 0;
  int n = 0, i;
  // A release before the `if` and one inside it.
  always @(posedge clk) begin
    release v;
    if (n[0]) v = v + 8'd1;
    else begin
      release w;
      v = v + 8'd2;
    end
    n <= n + 1;
  end
  // A release in each of 1 to 4 loop iterations.
  always @(posedge clk) begin
    w <= w + 8'd3;
    i = 0;
    while (i <= k) begin
      release sum;
      i = i + 1;
      sum = sum + 8'(i);
    end
    k = k + 2'd1;
  end
  initial begin
    repeat (8) begin #5 clk = 1; #5 clk = 0; end
    #1 force v = 8'h77;
    force w = 8'h99;
    force sum = 8'h05;
    repeat (3) begin #5 clk = 1; #5 clk = 0; end
    #1 force w = 8'h11;           // lifted one clock later: n is odd at the next one
    repeat (3) begin #5 clk = 1; #5 clk = 0; end
    #1 $finish;
  end
  always @(negedge clk) $display("T|%0t v=%h w=%h sum=%h k=%h n=%0d", $time, v, w, sum, k, n);
endmodule
"#;

fn run(design: &str, mode: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_release_idle_compiled_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), design).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--verbose", "-s", "top", "design.sv"])
        .current_dir(&dir)
        .env("XEZIM_PROFILE_TIMING", "1")
        .envs(mode.iter().copied())
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// The default engines, the interpreter for class methods, and 4-state code
/// where the 2-state engine would run.
const MODES: [&[(&str, &str)]; 3] = [
    &[],
    &[("XEZIM_COMPILE_METHODS", "0")],
    &[("XEZIM_TWO_STATE", "0")],
];

/// `key=<n>` on the first `[PROF]` line that has it.
fn count(text: &str, key: &str) -> u64 {
    text.lines()
        .filter(|l| l.starts_with("[PROF] "))
        .find_map(|l| {
            l.split_whitespace()
                .find_map(|f| f.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
        })
        .unwrap_or_else(|| panic!("no `{key}=` count:\n{text}"))
}

#[test]
fn idle_release_in_compiled_code_skips_the_interpreter() {
    let expected = [
        "T|10 v=01 wn=03 m=0123 pa=02 net=5b y=05 yrel=1",
        "T|20 v=02 wn=06 m=0123 pa=04 net=5c y=0a yrel=2",
        "T|30 v=f1 wn=09 m=0123 pa=06 net=5d y=0f yrel=3",
        "T|40 v=f2 wn=2c m=0123 pa=08 net=5e y=14 yrel=4",
        "T|50 v=f3 wn=2f m=4123 pa=0a net=5f y=19 yrel=5",
        "T|60 v=f4 wn=12 m=4523 pa=35 net=60 y=1e yrel=6",
        "T|70 v=f5 wn=15 m=4563 pa=37 net=61 y=23 yrel=7",
        "T|80 v=f6 wn=18 m=c567 pa=39 net=62 y=28 yrel=9",
        "T|90 v=f7 wn=1b m=8567 pa=3b net=63 y=2d yrel=10",
        "T|92 same-step v=77 wn=1b",
        "T|100 v=78 wn=1e m=8967 pa=3d net=64 y=32 yrel=11",
        "T|110 v=79 wn=21 m=89a7 pa=3f net=65 y=37 yrel=12",
    ];
    for mode in MODES {
        let text = run(DESIGN, mode);
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(lines, expected, "{mode:?}\n{text}");
        assert_eq!(count(&text, "release_noop_skips"), 43, "{text}");
        assert_eq!(count(&text, "release_target_walks"), 38, "{text}");
        assert_eq!(count(&text, "release_index_evals"), 9, "{text}");
        // The releases left in the interpreter, the forces, the `assign`
        // and the `$display` calls: 90 before, with each idle release.
        assert_eq!(count(&text, "fallbacks"), 47, "{mode:?}\n{text}");
    }
}

#[test]
fn idle_release_in_two_state_code_skips_the_interpreter() {
    let expected = [
        "T|10 v=11 w=42 big=0000000010000000000000006 cnt=03 k=0 n=1",
        "T|20 v=12 w=44 big=000000002000000000000000b cnt=06 k=1 n=2",
        "T|30 v=13 w=46 big=0000000030000000000000010 cnt=09 k=2 n=3",
        "T|40 v=14 w=48 big=0000000040000000000000015 cnt=0c k=3 n=4",
        "T|50 v=15 w=4a big=000000005000000000000001a cnt=0f k=4 n=5",
        "T|60 v=16 w=4c big=000000006000000000000001f cnt=12 k=5 n=6",
        "T|70 v=17 w=4e big=0000000070000000000000024 cnt=15 k=6 n=7",
        "T|80 v=18 w=50 big=0000000080000000000000029 cnt=18 k=7 n=8",
        "T|90 v=19 w=52 big=000000009000000000000002e cnt=1b k=8 n=9",
        "T|100 v=1a w=54 big=00000000a0000000000000033 cnt=1e k=9 n=10",
        "T|110 v=1b w=56 big=00000000b0000000000000038 cnt=21 k=a n=11",
        "T|120 v=1c w=58 big=00000000c000000000000003d cnt=24 k=b n=12",
        "T|141 v=78 w=9b big=0000000010000000000000008 cnt=27 k=c n=13",
        "T|151 v=79 w=9d big=000000002000000000000000d cnt=2a k=d n=14",
        "T|161 v=7a w=9f big=0000000030000000000000012 cnt=2d k=e n=15",
        "T|171 v=7b w=a1 big=0000000040000000000000017 cnt=30 k=f n=16",
    ];
    for mode in MODES {
        let text = run(TWO_STATE_DESIGN, mode);
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(lines, expected, "{mode:?}\n{text}");
        assert_eq!(count(&text, "release_noop_skips"), 46, "{text}");
        assert_eq!(count(&text, "release_target_walks"), 5, "{text}");
        // The `$display` calls and the forces: 48 before, with each idle
        // release of the two clocked blocks.
        assert_eq!(count(&text, "fallbacks"), 18, "{mode:?}\n{text}");
    }
}

#[test]
fn idle_release_under_control_flow_skips_the_interpreter() {
    let expected = [
        "T|10 v=12 w=43 sum=01 k=1 n=1",
        "T|20 v=13 w=46 sum=04 k=2 n=2",
        "T|30 v=15 w=49 sum=0a k=3 n=3",
        "T|40 v=16 w=4c sum=14 k=0 n=4",
        "T|50 v=18 w=4f sum=15 k=1 n=5",
        "T|60 v=19 w=52 sum=18 k=2 n=6",
        "T|70 v=1b w=55 sum=1e k=3 n=7",
        "T|80 v=1c w=58 sum=28 k=0 n=8",
        "T|91 v=79 w=9c sum=06 k=1 n=9",
        "T|101 v=7a w=9f sum=09 k=2 n=10",
        "T|111 v=7c w=a2 sum=0f k=3 n=11",
        "T|122 v=7d w=11 sum=19 k=0 n=12",
        "T|132 v=7f w=14 sum=1a k=1 n=13",
        "T|142 v=80 w=17 sum=1d k=2 n=14",
    ];
    for mode in MODES {
        let text = run(CONTROL_FLOW_DESIGN, mode);
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(lines, expected, "{mode:?}\n{text}");
        if mode.is_empty() {
            assert_eq!(count(&text, "two_state_evals"), 25, "{text}");
        }
        assert_eq!(count(&text, "release_noop_skips"), 44, "{text}");
        assert_eq!(count(&text, "release_target_walks"), 10, "{text}");
        // The releases that lift a force and the `$display` calls: 68
        // before, with each idle release.
        assert_eq!(count(&text, "fallbacks"), 24, "{mode:?}\n{text}");
    }
}
