//! §10.6.1, §10.6.2: a `release` or `deassign` while no `force` and no
//! procedural continuous `assign` is active anywhere has nothing to lift, so
//! it returns without resolving its target. A testbench that releases its
//! idle forces at every clock (`if (mode) force x.m = v; else release x.m;`
//! in hundreds of generate blocks) spent most of its run resolving those
//! paths. The design releases a net, a variable, a struct member, a port and
//! a procedural assign target at every clock while nothing is overridden,
//! then exercises the full path: a release right after a force, a whole
//! struct forced and one member released and the reverse, a force on a
//! port's actual and on the port, and a procedural assign under a force.
//! Then the idle releases run again. The values are the ones Icarus 13
//! prints, except where noted below; the `[PROF]` counters
//! (`XEZIM_PROFILE_TIMING=1`) count the releases that returned at once and
//! those that resolved their target. A force that no override table records
//! (part of an element of an array in the packed memory, alone or in a
//! concatenation) lands as a plain write, and its release must still re-arm
//! the flops whose output it changed.
use std::process::Command;

const DESIGN: &str = r#"
`timescale 1ns/1ns
module child (input logic [3:0] p, output logic [3:0] q);
  assign q = p + 4'd1;
endmodule

module top;
  typedef struct packed {
    logic [3:0] hi;
    logic [3:0] lo;
  } pair_t;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [3:0] a = 4'd3, b = 4'd9;
  wire [3:0] n = a;
  logic [3:0] v = 4'd5;
  wire pair_t sn;
  assign sn = {a, b};
  logic [3:0] pv;
  wire [3:0] w = a;
  wire [3:0] cq;
  child u (.p(w), .q(cq));
  bit quiet = 1;
  int idle = 0;

  // Releases of targets nothing forces, at every clock while `quiet`.
  always @(posedge clk)
    if (quiet) begin
      release n;
      release v;
      release sn.lo;
      release u.p;
      deassign pv;
      idle++;
    end

  initial begin
    #100;
    $display("T| idle=%0d n=%0d v=%0d sn=%h cq=%0d", idle, n, v, sn, cq);
    quiet = 0;
    // A release right after a force: the net takes its driver's value again,
    // the variable keeps the forced value until it is written.
    force n = 4'd7;
    force v = 4'd8;
    #2 $display("T| forced n=%0d v=%0d", n, v);
    release n;
    release v;
    #2 $display("T| released n=%0d v=%0d", n, v);
    // The whole struct forced, one member released, then the rest.
    force sn = 8'hc4;
    #2 release sn.lo;
    #2 $display("T| member released sn=%h", sn);
    release sn;
    #2 $display("T| struct released sn=%h", sn);
    // One member forced, the whole struct released.
    force sn.hi = 4'h1;
    #2 $display("T| member forced sn=%h", sn);
    release sn;
    #2 $display("T| struct released sn=%h", sn);
    // A force on the port's actual, then on the port itself.
    force w = 4'd10;
    #2 $display("T| actual forced cq=%0d", cq);
    release w;
    #2 $display("T| actual released cq=%0d", cq);
    force u.p = 4'd12;
    #2 $display("T| port forced cq=%0d", cq);
    release u.p;
    #2 $display("T| port released cq=%0d", cq);
    // A procedural assign underneath a force.
    assign pv = a;
    force pv = b;
    #2 $display("T| assign and force pv=%0d", pv);
    release pv;
    #2 $display("T| force released pv=%0d", pv);
    a = 4'd4;
    #2 $display("T| assign follows pv=%0d", pv);
    deassign pv;
    a = 4'd6;
    #2 $display("T| deassigned pv=%0d n=%0d", pv, n);
    // Nothing is forced or assigned any more.
    quiet = 1;
    #100 $display("T| idle=%0d n=%0d v=%0d sn=%h cq=%0d", idle, n, v, sn, cq);
    $finish;
  end
endmodule
"#;

// Forces on a variable's bit at a run-time index (§10.6.2 allows a select
// only of a net, and only a constant one: Icarus 13 rejects these; xezim
// makes each a plain write). After the release each flop's next edge stores `d` again, as
// a released variable keeps its value only until it is next assigned.
const UNTRACKED: &str = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0, rst = 0;
  logic [3:0] d = 4'h0;
  // In the packed memory (`XEZIM_PACKED_MEM_MIN_CELLS=2`), which forces
  // whole elements only: a force of part of an element is a plain write.
  logic [3:0] f [0:3], g [0:3], h [0:3], k [0:3];
  int i = 1;
  always_ff @(posedge clk) f[0] <= d;
  always_ff @(posedge clk or posedge rst) if (rst) g[0] <= 0; else g[0] <= d;
  always_ff @(posedge clk) h[0] <= d;
  always_ff @(posedge clk) k[0] <= d;
  task tick(); #1 clk = 1; #1 clk = 0; endtask
  initial begin
    rst = 1; #1 rst = 0; repeat (5) tick();
    force f[0][i] = 1'b1; #1 release f[0][i]; #1 tick(); tick();
    $display("T| plain flop f=%h", f[0]);
    force g[0][i] = 1'b1; #1 release g[0][i]; #1 tick(); tick();
    $display("T| reset flop g=%h", g[0]);
    force {h[0][i], k[0][i]} = 2'b11; #1 release {h[0][i], k[0][i]}; #1 tick(); tick();
    $display("T| concat h=%h k=%h", h[0], k[0]);
    // Two such forces outstanding: the first release re-arms both flops.
    force f[0][i] = 1'b1; force g[0][i] = 1'b1; #1 release f[0][i]; release g[0][i]; #1 tick(); tick();
    $display("T| both f=%h g=%h", f[0], g[0]);
    $finish;
  end
endmodule
"#;

/// Simulate `design` with the release counters on; stdout and stderr.
fn simulate(design: &str, tag: &str) -> String {
    simulate_with(design, tag, &[])
}

/// `simulate` with extra environment variables.
fn simulate_with(design: &str, tag: &str, envs: &[(&str, &str)]) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_release_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, design).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .env("XEZIM_PROFILE_TIMING", "1")
        .envs(envs.iter().copied())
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

/// The `release_noop_skips` and `release_target_walks` counters.
fn release_counts(text: &str) -> (u64, u64) {
    let line = text
        .lines()
        .find(|l| l.starts_with("[PROF] release_noop_skips="))
        .unwrap_or_else(|| panic!("missing the release counters:\n{text}"));
    let count = |key: &str| -> u64 {
        line.split_whitespace()
            .find_map(|w| w.strip_prefix(key))
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("missing {key} in {line}"))
    };
    (count("release_noop_skips="), count("release_target_walks="))
}

#[test]
fn release_with_no_override_active_skips_its_target() {
    let text = simulate(DESIGN, "idle");
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T| ")).collect();
    // `release sn.lo` under a force of the whole struct gives the member its
    // driver's bits again and leaves `sn.hi` forced.
    assert_eq!(
        lines,
        [
            "T| idle=10 n=3 v=5 sn=39 cq=4",
            "T| forced n=7 v=8",
            "T| released n=3 v=8",
            "T| member released sn=c9",
            "T| struct released sn=39",
            "T| member forced sn=19",
            "T| struct released sn=39",
            "T| actual forced cq=11",
            "T| actual released cq=4",
            "T| port forced cq=13",
            "T| port released cq=4",
            "T| assign and force pv=9",
            "T| force released pv=3",
            "T| assign follows pv=4",
            "T| deassigned pv=4 n=6",
            "T| idle=20 n=6 v=8 sn=69 cq=7",
        ],
        "{text}"
    );
    // 20 idle clocks of five releases each return at once; the nine releases
    // made while an override is active resolve their targets.
    assert_eq!(release_counts(&text), (100, 9), "{text}");
}

#[test]
fn release_after_an_untracked_force_rearms_the_flops() {
    // Both of the edge gate's modes: armed by writes, and comparing input
    // snapshots (`XEZIM_ARMED_EDGE=0`).
    for (mode, gate) in [("armed", "1"), ("snapshot", "0")] {
        let envs = [
            ("XEZIM_PACKED_MEM_MIN_CELLS", "2"),
            ("XEZIM_ARMED_EDGE", gate),
        ];
        let text = simulate_with(UNTRACKED, &format!("untracked_{mode}"), &envs);
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T| ")).collect();
        assert_eq!(
            lines,
            [
                "T| plain flop f=0",
                "T| reset flop g=0",
                "T| concat h=0 k=0",
                "T| both f=0 g=0",
            ],
            "{mode}: {text}"
        );
        // Each release after an untracked force takes the full path, and its
        // re-arming of every flop also covers the second of the two forces
        // outstanding at the end, whose release then returns at once.
        assert_eq!(release_counts(&text), (1, 4), "{mode}: {text}");
    }
}

/// A bit store into an idle flop's output, then the same into another
/// flop's and a release of it while nothing is overridden: the release
/// returns at once, and the flops' next edges still put their input back.
/// Before stores woke a skipped flop, both kept the stored bit here; the
/// full release path used to hide that by re-arming every flop. Icarus and
/// Verilator agree.
#[test]
fn idle_release_after_a_store_leaves_the_flops_to_their_next_edge() {
    const SRC: &str = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0; logic [3:0] d = 4'h0, a4, a6; int i = 1;
  always @(posedge clk) a4 <= d;
  always @(posedge clk) a6 <= d;
  task tick(); #1 clk = 1; #1 clk = 0; endtask
  initial begin
    repeat (5) tick();
    a4[i] = 1; #1 tick(); tick();
    a6[i] = 1; #1; release a6; #1 tick(); tick();
    $display("T| a4=%h a6=%h", a4, a6); $finish;
  end
endmodule
"#;
    let text = simulate(SRC, "store");
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T| ")).collect();
    assert_eq!(lines, ["T| a4=0 a6=0"], "{text}");
    assert_eq!(release_counts(&text), (1, 0), "{text}");
}

/// `[PROF] release_index_evals`: the releases that evaluated an index of
/// their target.
fn release_index_evals(text: &str) -> u64 {
    text.lines()
        .find(|l| l.starts_with("[PROF] release_noop_skips="))
        .and_then(|l| {
            l.split_whitespace()
                .find_map(|w| w.strip_prefix("release_index_evals="))
        })
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("missing release_index_evals:\n{text}"))
}

/// §10.6.2: a release takes its target's indices when it runs. With nothing
/// overridden its bits are not even resolved, so an index that only reads
/// (`release n[k]`) is not evaluated, while one that calls a function or
/// increments (`release n[f()]`, `release n[j++]`) still runs once per
/// release: 10 idle clocks of three releases run `f` and `j++` 10 times
/// each and evaluate 20 indices (`[PROF] release_index_evals`). Under a
/// force each of the three evaluates its index once and releases its bit;
/// bit 0 stays forced. Icarus 13 rejects a release at a run-time index, so
/// the values follow §10.6.2.
#[test]
fn idle_release_evaluates_only_indices_with_side_effects() {
    const SRC: &str = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [3:0] x = 4'h5;
  wire [3:0] n = x;
  int k = 1, j = 0, calls = 0, idle = 0;
  bit quiet = 1;
  function automatic int f();
    calls++;
    return 2;
  endfunction
  always @(posedge clk)
    if (quiet) begin
      release n[k];
      release n[f()];
      release n[j++];
      idle++;
    end
  initial begin
    #100 $display("T| idle=%0d calls=%0d j=%0d n=%b", idle, calls, j, n);
    quiet = 0;
    force n = 4'ha;
    j = 3;
    #1 release n[k];
    release n[f()];
    release n[j++];
    #1 $display("T| released calls=%0d j=%0d n=%b", calls, j, n);
    $finish;
  end
endmodule
"#;
    let text = simulate(SRC, "index_effects");
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T| ")).collect();
    assert_eq!(
        lines,
        [
            "T| idle=10 calls=10 j=10 n=0101",
            "T| released calls=11 j=4 n=0100",
        ],
        "{text}"
    );
    assert_eq!(release_counts(&text), (30, 3), "{text}");
    assert_eq!(release_index_evals(&text), 23, "{text}");
}

/// §10.6.2: while a force is active elsewhere, a release of a target that
/// nothing forces (`release n[f()]`, `y` forced) resolves it, and its call
/// index runs exactly once per release: the call made before the check
/// for an idle release is not made again. `n` keeps its driver's value.
#[test]
fn release_of_an_unforced_target_runs_its_call_index_once() {
    const SRC: &str = r#"
module top;
  logic [3:0] x = 4'h5, y = 0;
  wire [3:0] n = x;
  int calls = 0;
  function automatic int f();
    calls++;
    return 2;
  endfunction
  initial begin
    force y = 4'h3;
    release n[f()];
    #1 $display("T| calls=%0d n=%b y=%b", calls, n, y);
    release n[f()];
    release n[f()];
    #1 $display("T| calls=%0d n=%b y=%b", calls, n, y);
    $finish;
  end
endmodule
"#;
    let text = simulate(SRC, "unforced_call_index");
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T| ")).collect();
    assert_eq!(
        lines,
        ["T| calls=1 n=0101 y=0011", "T| calls=3 n=0101 y=0011"],
        "{text}"
    );
    assert_eq!(release_counts(&text), (0, 3), "{text}");
    assert_eq!(release_index_evals(&text), 3, "{text}");
}
