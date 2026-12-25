//! §4.4.2.2, §10.3.3: with `--late-zero-delays`, zero-delay loops end at the
//! settle limit. A loop of zero-delay assignments, or of zero-delay gates or primitives, changes
//! its nets in every late round of the time slot. Once a bit has changed
//! as often as the settle limit, the run warns as a settle does, naming
//! the nets still changing and their drivers, stops updating those on a
//! cycle and goes on: the other nets' updates, those queued later in the
//! slot included, still commit. The changes that zero-delay drivers make
//! count. An update that a process's write queues starts its net's count
//! again, as a settle does with no delay, so a loop through a process (an
//! event or `wait` control, `#0`, a nonblocking assignment, a `->>`
//! trigger) runs as it does with no delay, up to 100 times the settle
//! limit of rounds in a slot. Past that every update counts, and the nets
//! it stops run their drivers again before time moves on or the run ends.
//! A change that reaches a stopped net runs its own zero-delay drivers
//! again, so a write that ends the loop takes effect, after a restore from
//! a checkpoint too; past that bound, each net does so once in the slot. A
//! chain of zero-delay hops, through the bits of one vector too, changes
//! each bit once or twice and runs to its end, and so does a net on no
//! loop that changes at every hop. A loop stops as a whole, though a net
//! it feeds changes faster, and an update in flight when it stops still
//! commits. A chain through the bits of one vector counts as a loop: one
//! that carries a net changing as often as the settle limit can stop too.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A fresh directory for the runs of test `name`.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_zd_loop_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp directory");
    dir
}

/// Run `t.sv` in `dir` with `args`; fails if it does not finish within a
/// minute.
fn run_in(dir: &Path, name: &str, args: &[&str]) -> (String, String) {
    run_in_env(dir, name, args, &[])
}

/// `run_in` with the environment variables `envs` set. Zero-delay updates
/// are late in every run here.
fn run_in_env(dir: &Path, name: &str, args: &[&str], envs: &[(&str, &str)]) -> (String, String) {
    let out_path = dir.join(format!("{name}.out"));
    let err_path = dir.join(format!("{name}.err"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--no-cache", "--late-zero-delays"])
        .args(["-s", "top", "t.sv"])
        .args(args)
        .envs(envs.iter().copied())
        .current_dir(dir)
        .stdout(Stdio::from(std::fs::File::create(&out_path).unwrap()))
        .stderr(Stdio::from(std::fs::File::create(&err_path).unwrap()))
        .spawn()
        .expect("run xezim");
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = std::fs::remove_dir_all(dir);
            panic!("{name}: the run did not finish");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = std::fs::read_to_string(&out_path).unwrap_or_default();
    let err = std::fs::read_to_string(&err_path).unwrap_or_default();
    assert!(status.success(), "{name}: {status}\n{out}\n{err}");
    (out, err)
}

/// Run `src` in the binary; fails if it does not finish within a minute.
fn run(name: &str, src: &str) -> (String, String) {
    let dir = temp_dir(name);
    std::fs::write(dir.join("t.sv"), src).expect("write source");
    let res = run_in(&dir, name, &[]);
    let _ = std::fs::remove_dir_all(&dir);
    res
}

fn t_lines(out: &str) -> Vec<&str> {
    out.lines().filter(|l| l.starts_with('T')).collect()
}

/// The loop warns, naming its nets and the assignments driving them.
fn assert_loop_warned(name: &str, err: &str, nets: &[&str]) {
    assert!(
        err.contains("settle limit hit"),
        "{name}: no settle-limit warning:\n{err}"
    );
    for n in nets {
        assert!(
            err.contains(&format!("         {n} = ")),
            "{name}: the warning does not name `{n}`:\n{err}"
        );
    }
    assert!(err.contains("driven by cont-assign at"), "{name}:\n{err}");
}

#[test]
fn a_zero_delay_oscillator_stops_at_the_settle_limit() {
    let (out, err) = run(
        "osc",
        r#"
`timescale 1ns/1ns
module top;
  logic e = 0; wire a, b;
  assign #(0, 0) a = e ? ~a : 1'b0;
  assign #(0, 0) b = a;
  initial begin
    #1 $display("T %b %b", a, b);
    #1 e = 1;
    #1 $display("T after");
    e = 0;
    #1 $display("T %b %b", a, b);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T 0 0", "T after", "T 0 0"], "{out}");
    assert_loop_warned("osc", &err, &["a", "b"]);
}

#[test]
fn a_ring_of_two_zero_delay_nets_stops_at_the_settle_limit() {
    let (out, err) = run(
        "ring2",
        r#"
`timescale 1ns/1ns
module top;
  logic en = 0; wire a, b;
  assign #(0, 0) a = en & ~b;
  assign #(0, 0) b = a;
  initial begin
    #1 en = 1;
    #1 $display("T%0t after", $time);
    en = 0;
    #1 $display("T%0t a=%b b=%b", $time, a, b);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T2 after", "T3 a=0 b=0"], "{out}");
    assert_loop_warned("ring2", &err, &["a", "b"]);
}

#[test]
fn a_ring_of_zero_delay_gates_stops_at_the_settle_limit() {
    let (out, err) = run(
        "ring_gate",
        r#"
`timescale 1ns/1ns
module top;
  logic en = 0; wire a, b;
  nand #(0, 0) g1 (a, en, b);
  buf #(0, 0) g2 (b, a);
  initial begin
    #1 en = 1;
    #1 $display("T%0t after", $time);
    en = 0;
    #1 $display("T%0t a=%b b=%b", $time, a, b);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T2 after", "T3 a=1 b=1"], "{out}");
    assert_loop_warned("ring_gate", &err, &["a", "b"]);
}

#[test]
fn a_ring_through_a_zero_delay_udp_stops_at_the_settle_limit() {
    let (out, err) = run(
        "ring_udp",
        r#"
`timescale 1ns/1ns
primitive inv (o, i);
  output o; input i;
  table 0 : 1; 1 : 0; endtable
endprimitive
module top;
  logic en = 0; wire a, b, c;
  and #(0, 0) g1 (a, en, c);
  inv #(0, 0) u1 (b, a);
  buf #(0, 0) g2 (c, b);
  initial begin
    #1 en = 1;
    #1 $display("T%0t after", $time);
    en = 0;
    #1 $display("T%0t a=%b b=%b c=%b", $time, a, b, c);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T2 after", "T3 a=0 b=1 c=1"], "{out}");
    assert_loop_warned("ring_udp", &err, &["a", "c"]);
}

/// A flop whose clock is a zero-delay function of its own output: each
/// clock edge it raises flips the clock back.
#[test]
fn a_flop_clocking_itself_through_a_zero_delay_stops_at_the_settle_limit() {
    let (out, err) = run(
        "ckb",
        r#"
`timescale 1ns/1ns
module top;
  logic en = 0, q = 0; wire ck; int n = 0;
  assign #(0, 0) ck = en & ~q;
  always @(posedge ck) begin q = 1; n++; end
  always @(negedge ck) q = 0;
  initial begin
    #1 en = 1;
    #1 $display("T ckb %0d", n > 0);
    en = 0;
    #1 $display("T ckb %b %b", ck, q);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T ckb 1", "T ckb 0 0"], "{out}");
    assert_loop_warned("ckb", &err, &["ck"]);
}

/// 3000 zero-delay hops, more than the settle limit's rounds: each net
/// changes once, so the chain runs to its end without a warning.
#[test]
fn a_long_zero_delay_chain_runs_to_its_end() {
    let (out, err) = run(
        "chain",
        r#"
`timescale 1ns/1ns
module hop(input logic a, output wire y); assign #(0, 0) y = a; endmodule
module top;
  logic s = 0; wire [3000:0] c; assign c[0] = s;
  hop h[2999:0] (.a(c[2999:0]), .y(c[3000:1]));
  initial begin
    #1 s = 1;
    #1 $display("T chain %b %b", c[3000], &c);
    s = 0;
    #1 $display("T chain %b %b", c[3000], |c);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T chain 1 1", "T chain 0 0"], "{out}");
    assert!(!err.contains("settle limit"), "{err}");
}

/// The parity of a chain of zero-delay hops changes at every hop, more
/// often than the settle limit, but is on no loop: it runs to its end with
/// no warning, and so does a copy of it. Seven hops with `--settle-limit 4`,
/// and 1501 with the default limit.
#[test]
fn a_net_on_no_loop_is_never_stopped() {
    let dir = temp_dir("parity");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0; wire [7:0] t; wire p, q;
  assign t[0] = a;
  for (genvar g = 0; g < 7; g++) begin : x
    assign #(0, 0) t[g + 1] = t[g];
  end
  assign #(0, 0) p = ^t[7:1];
  assign #(0, 0) q = p;
  initial begin
    #1 a = 1;
    #1 $display("T t=%b p=%b q=%b", t, p, q);
    a = 0;
    #1 $display("T t=%b p=%b q=%b", t, p, q);
    a = 1;
    #1 $display("T t=%b p=%b q=%b", t, p, q);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    let (out, err) = run_in(&dir, "parity", &["--settle-limit", "4"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        t_lines(&out),
        [
            "T t=11111111 p=1 q=1",
            "T t=00000000 p=0 q=0",
            "T t=11111111 p=1 q=1"
        ],
        "{out}"
    );
    assert!(!err.contains("settle limit"), "{err}");
    let (out, err) = run(
        "parity_long",
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0; wire [1501:0] t; wire p, q;
  assign t[0] = a;
  for (genvar g = 0; g < 1501; g++) begin : x
    assign #(0, 0) t[g + 1] = t[g];
  end
  assign #(0, 0) p = ^t[1501:1];
  assign #(0, 0) q = p;
  initial begin
    #1 a = 1;
    #1 $display("T %b p=%b q=%b", &t, p, q);
    a = 0;
    #1 $display("T %b p=%b q=%b", |t, p, q);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T 1 p=1 q=1", "T 0 p=0 q=0"], "{out}");
    assert!(!err.contains("settle limit"), "{err}");
}

/// Each net goes by its own count: a pulse that ripples down a chain of
/// `#0` hops, changing each bit twice, runs to its end with no warning
/// while the parity of another chain changes at every hop, and its edge at
/// the end of the chain is seen. Twelve hops with `--settle-limit 4`, and
/// 1300 with the default limit.
#[test]
fn a_pulse_beside_a_busy_net_runs_to_its_end() {
    let dir = temp_dir("pulse");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  logic a = 0; wire [12:0] t, u; wire d, p; integer n = 0;
  assign #(0, 0) d = a;
  assign t[0] = a & ~d;
  assign u[0] = a;
  for (genvar g = 0; g < 12; g++) begin : x
    assign #(0, 0) t[g + 1] = t[g];
    assign #(0, 0) u[g + 1] = u[g];
  end
  assign #(0, 0) p = ^u[12:1];
  always @(posedge t[12]) n = n + 1;
  initial begin
    repeat (2) begin
      #1 a = 1;
      #1 $display("T %b %b %b %0d", t, u, p, n);
      a = 0;
      #1 $display("T %b %b %b %0d", t, u, p, n);
    end
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    let (out, err) = run_in(&dir, "pulse", &["--settle-limit", "4"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        t_lines(&out),
        [
            "T 0000000000000 1111111111111 0 1",
            "T 0000000000000 0000000000000 0 1",
            "T 0000000000000 1111111111111 0 2",
            "T 0000000000000 0000000000000 0 2"
        ],
        "{out}"
    );
    assert!(!err.contains("settle limit"), "{err}");
    let (out, err) = run(
        "pulse_long",
        r#"
`timescale 1ns/1ns
module top;
  localparam K = 1300;
  logic a = 0; wire [K:0] t, u; wire d, p; integer n = 0;
  assign #(0, 0) d = a;
  assign t[0] = a & ~d;
  assign u[0] = a;
  for (genvar g = 0; g < K; g++) begin : x
    assign #(0, 0) t[g + 1] = t[g];
    assign #(0, 0) u[g + 1] = u[g];
  end
  assign #(0, 0) p = ^u[K:1];
  always @(posedge t[K]) n = n + 1;
  initial begin
    repeat (2) begin
      #1 a = 1;
      #1 $display("T %0d %b %b %0d", $countones(t), &u, p, n);
      a = 0;
      #1 $display("T %0d %b %b %0d", $countones(t), |u, p, n);
    end
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        t_lines(&out),
        ["T 0 1 0 1", "T 0 0 0 1", "T 0 1 0 2", "T 0 0 0 2"],
        "{out}"
    );
    assert!(!err.contains("settle limit"), "{err}");
}

/// A loop stops at the settle limit by its own count though a net it feeds
/// changes twice as often and reaches the limit first; a pulse rippling
/// down a chain beside it runs to its end. The change that ends the loop
/// reaches its stopped nets.
#[test]
fn a_loop_stops_though_a_net_it_feeds_changes_faster() {
    let dir = temp_dir("follower");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  logic e = 0; wire a, b, p, d; wire [3:0] f; wire [8:0] t; integer n = 0;
  assign #(0, 0) a = e & ~b;
  assign #(0, 0) b = a;
  assign #(0, 0) p = a ^ b;
  assign #(0, 0) f = {4{p}};
  assign #(0, 0) d = e;
  assign t[0] = e & ~d;
  for (genvar g = 0; g < 8; g++) begin : x
    assign #(0, 0) t[g + 1] = t[g];
  end
  always @(posedge t[8]) n = n + 1;
  initial begin
    #1 e = 1;
    #1 $display("T t=%b n=%0d", t, n);
    e = 0;
    #1 $display("T %b %b %b %b t=%b n=%0d", a, b, p, f, t, n);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    let (out, err) = run_in(&dir, "follower", &["--settle-limit", "4"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        t_lines(&out),
        ["T t=000000000 n=1", "T 0 0 0 0000 t=000000000 n=1"],
        "{out}"
    );
    assert_loop_warned("follower", &err, &["a"]);
    assert!(err.contains("exhausted 1 time(s)"), "{err}");
}

/// A loop stops as a whole: once its fastest net reaches the settle limit,
/// the slower nets of its cycle stop with it, so their next change does not
/// start it again. Each run warns once for each time the loop starts, and
/// the fastest net changes about as often as the limit. The nets of each
/// loop change every round and every second round, and in the last also
/// every 128 rounds (`q[6]`).
#[test]
fn a_loop_stops_as_a_whole_though_its_nets_change_at_different_rates() {
    let loops = [
        (
            "rates",
            "assign #(0, 0) a = e & ~a & ~(b & ~e);
  assign #(0, 0) b = e & (a ^ b);",
        ),
        (
            "rates3",
            "assign #(0, 0) a = e & (~a | (b & 1'b0));
  assign #(0, 0) c = e & (a ? ~c : c);
  assign #(0, 0) b = c;
  assign d = a ^ b;",
        ),
        (
            "slow",
            "wire [6:0] q;
  assign #(0, 0) a = e & ~a & ~(b & ~e);
  assign #(0, 0) q = e ? q + {6'd0, a} : 7'd0;
  assign #(0, 0) b = q[6];",
        ),
    ];
    for (name, body) in loops {
        let dir = temp_dir(name);
        std::fs::write(
            dir.join("t.sv"),
            format!(
                r#"
`timescale 1ns/1ns
module top;
  logic e = 0, x = 0; wire a, b, c, d, w; integer n = 0;
  always @(a) n = n + 1;
  assign #(0, 0) w = x;
  {body}
  initial begin
    #1 e = 1; x = 1;
    #1 $display("T1 n=%0d w=%b", n, w);
    #1 $display("T2 n=%0d", n);
    e = 0;
    #1 $display("T3 a=%b b=%b n=%0d", a, b, n);
    n = 0;
    #1 e = 1;
    #1 $display("T4 n=%0d", n);
    $finish;
  end
endmodule
"#
            ),
        )
        .expect("write source");
        for limit in [8u64, 1000] {
            let arg = limit.to_string();
            let (out, err) = run_in(&dir, name, &["--settle-limit", &arg]);
            let lines = t_lines(&out);
            assert_eq!(lines.len(), 4, "{name} {limit}: {out}");
            assert!(lines[2].starts_with("T3 a=0 b=0 "), "{name} {limit}: {out}");
            assert!(err.contains("exhausted 2 time(s)"), "{name} {limit}: {err}");
            let n: Vec<u64> = lines
                .iter()
                .filter_map(|l| l.split("n=").nth(1)?.split(' ').next()?.parse().ok())
                .collect();
            for &k in [n[0], n[3]].iter() {
                assert!(
                    (limit..2 * limit + 8).contains(&k),
                    "{name} {limit}: {k} changes\n{out}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// An update in flight when a loop stops commits, and the nets it reaches
/// follow it: the first change of a slower net of the loop, a change from
/// outside the loop that reaches it then, the last changes of a loop about
/// to end, and a process's write that ends the loop. Each takes `K` rounds
/// to arrive, from just before the settle limit to past it, and each run
/// warns at most once for each time the loop starts.
#[test]
fn a_change_in_flight_when_a_loop_stops_commits() {
    let short: Vec<u64> = (3..=16).collect();
    let loops = [
        (
            "first",
            "assign #(0, 0) a = e & ~(a ^ (b & 1'b0));
  assign #(0, 0) b = x[K - 1].s | (a & 1'b0);",
            "b",
            "1",
            short.clone(),
            vec![998, 1001, 1003, 1005],
        ),
        (
            "outside",
            "assign #(0, 0) a = e & ~(a ^ (b & 1'b0));
  assign #(0, 0) b = (x[K - 1].s ^ x[K + 1].s ^ x[K + 3].s ^ x[K + 5].s) | (a & 1'b0);",
            "b",
            "0",
            short.clone(),
            vec![998, 1001, 1003, 1005],
        ),
        (
            "last",
            "assign #(0, 0) a = e & ~a & ~(c & 1'b0) & ~x[K - 1].s;
  assign #(0, 0) b = a;
  assign #(0, 0) c = b;",
            "{a, b, c}",
            "000",
            short.clone(),
            vec![998, 1001, 1003, 1005],
        ),
        (
            "write",
            "assign #(0, 0) a = e & ~a & ~b;
  assign #(0, 0) b = stop | (b & a);
  always @(a) begin n = n + 1; if (n == K) stop = 1; end",
            "{a, b}",
            "01",
            (3..=13).collect(),
            vec![1001, 1003, 1005],
        ),
    ];
    for (name, body, show, want, at_8, at_1000) in loops {
        let dir = temp_dir(name);
        let runs = at_8.iter().map(|&k| (8, k));
        for (limit, k) in runs.chain(at_1000.iter().map(|&k| (1000, k))) {
            std::fs::write(
                dir.join("t.sv"),
                format!(
                    r#"
`timescale 1ns/1ns
module top;
  parameter K = {k};
  logic e = 0, stop = 0; wire a, b, c; integer n = 0;
  genvar g;
  for (g = 0; g < K + 6; g = g + 1) begin : x
    wire s;
    if (g == 0) assign #(0, 0) s = e;
    else assign #(0, 0) s = x[g - 1].s;
  end
  {body}
  initial begin
    #1 e = 1;
    #1 $display("T %b", {show});
    $finish;
  end
endmodule
"#
                ),
            )
            .expect("write source");
            let arg = limit.to_string();
            let (out, err) = run_in(&dir, name, &["--settle-limit", &arg]);
            assert_eq!(
                t_lines(&out),
                [format!("T {want}")],
                "{name} {limit} K={k}: {out}"
            );
            let warned: u64 = err
                .split("exhausted ")
                .nth(1)
                .and_then(|t| t.split(' ').next()?.parse().ok())
                .unwrap_or(0);
            assert!(warned <= 2, "{name} {limit} K={k}: {err}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A change from outside a loop that reaches it after it stopped runs
/// through it, and each net it settles ends with its driver's value:
/// through a net of the loop that did not stop, through an assignment with
/// no delay, through a loop of three nets that was still going round, from
/// a loop that stopped too, and from a process's write once the slot's
/// rounds have saturated. The odd settle limit stops each loop at its
/// other value.
#[test]
fn a_change_from_outside_reaches_a_stopped_loop() {
    let near: Vec<u64> = (5..=30).collect();
    let loops = [
        (
            "member",
            "assign #(0, 0) a = e & ~a & ~b;
  assign #(0, 0) b = x[K - 1].s | (a & 1'b0);",
            "{a, b}",
            "01",
            false,
        ),
        (
            "plain",
            "assign w = ~x[K - 1].s;
  assign #(0, 0) a = e & ~a & w;",
            "{a, w}",
            "00",
            false,
        ),
        (
            "last",
            "assign #(0, 0) a = e & ~a & ~(c & 1'b0) & ~x[K - 1].s;
  assign #(0, 0) b = a;
  assign #(0, 0) c = b;",
            "{a, b, c}",
            "000",
            false,
        ),
        (
            "two",
            "assign #(0, 0) p = e & ~r & ~x[K - 1].s;
  assign #(0, 0) q = p;
  assign #(0, 0) r = q;
  assign #(0, 0) b = p & ~b;",
            "{p, q, r, b}",
            "0000",
            false,
        ),
        (
            "saturated",
            "assign #(0, 0) y = e & ~v;
  always @(y) begin v = y; n = n + 1; if (n == K) u = 1; end
  assign #(0, 0) a = e & ~a & ~b;
  assign #(0, 0) b = u | (a & 1'b0);",
            "{a, b}",
            "01",
            true,
        ),
    ];
    for (name, body, show, want, saturated) in loops {
        // Apart from the directories of the other tests' cases ("last").
        let dir = temp_dir(&format!("reach_{name}"));
        for limit in [8u64, 9] {
            let ks: Vec<u64> = if saturated {
                (100 * limit - 15..100 * limit + 30).collect()
            } else {
                near.clone()
            };
            for k in ks {
                std::fs::write(
                    dir.join("t.sv"),
                    format!(
                        r#"
`timescale 1ns/1ns
module top;
  parameter K = {k};
  logic e = 0, u = 0, v = 0; wire a, b, c, p, q, r, w, y; integer n = 0;
  genvar g;
  for (g = 0; g < K % 200 + 6; g = g + 1) begin : x
    wire s;
    if (g == 0) assign #(0, 0) s = e;
    else assign #(0, 0) s = x[g - 1].s;
  end
  {body}
  initial begin
    #1 e = 1;
    #1 $display("T %b", {show});
    $finish;
  end
endmodule
"#
                    ),
                )
                .expect("write source");
                let arg = limit.to_string();
                let (out, _) = run_in(&dir, name, &["--settle-limit", &arg]);
                assert_eq!(
                    t_lines(&out),
                    [format!("T {want}")],
                    "{name} {limit} K={k}: {out}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A ring that a change from outside ends settles every net of it to 0,
/// whenever that change arrives around the time the ring stops: rings of 5
/// and 8 separate nets and of the bits of one vector (4, 8 and 12 bits),
/// each ended by a chain of zero-delay hops and by a process's write, at
/// odd and even settle limits. A ring takes a round for each bit to go
/// round.
#[test]
fn a_ring_ended_from_outside_settles_every_net() {
    let mut rings: Vec<(String, String, u64)> = Vec::new();
    for n in [5u64, 8] {
        for (end, kill) in [("chain", "x[K - 1].s"), ("write", "u")] {
            let mut body = format!("wire [{}:0] o;\n", n - 1);
            for i in 0..n {
                body += &format!("  wire r{i}; assign o[{i}] = r{i};\n");
            }
            body += &format!("  assign #(0, 0) r0 = e & ~r{} & ~{kill};\n", n - 1);
            for i in 1..n {
                body += &format!("  assign #(0, 0) r{i} = r{};\n", i - 1);
            }
            rings.push((format!("nets{n}_{end}"), body, n));
        }
    }
    for n in [4u64, 8, 12] {
        for (end, kill) in [("chain", "x[K - 1].s"), ("write", "u")] {
            let body = format!(
                "wire [{m}:0] o;
  assign #(0, 0) o[0] = e & ~o[{m}] & ~{kill};
  for (g = 1; g < {n}; g = g + 1) begin : v
    assign #(0, 0) o[g] = o[g - 1];
  end",
                m = n - 1
            );
            rings.push((format!("vec{n}_{end}"), body, n));
        }
    }
    for (name, body, n) in rings {
        let dir = temp_dir(&name);
        let first = if n < 5 { 7 * n - 3 } else { 6 * n };
        for limit in [8u64, 9] {
            for k in first..first + 4 * n + 14 {
                std::fs::write(
                    dir.join("t.sv"),
                    format!(
                        r#"
`timescale 1ns/1ns
module top;
  parameter K = {k};
  logic e = 0, u = 0;
  genvar g;
  for (g = 0; g < K + 3; g = g + 1) begin : x
    wire s;
    if (g == 0) assign #(0, 0) s = e;
    else assign #(0, 0) s = x[g - 1].s;
  end
  always @(x[K - 1].s) if (x[K - 1].s) u = 1;
  {body}
  initial begin
    #1 e = 1;
    #1 $display("T %b", o);
    $finish;
  end
endmodule
"#
                    ),
                )
                .expect("write source");
                let arg = limit.to_string();
                let (out, _) = run_in(&dir, &name, &["--settle-limit", &arg]);
                let want = format!("T {}", "0".repeat(n as usize));
                assert_eq!(t_lines(&out), [want], "{name} {limit} K={k}: {out}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A ring ended by a write from outside the late rounds settles every net,
/// whenever the write lands around the time the ring stops: a process's
/// write to a bit of the ring's own vector, a force of a net of the ring,
/// a force, a release and a second force of the same value on a net that
/// feeds it, a process's write to what a force of a net of the ring reads
/// (§10.6.2), and a process's write to a cell of an array too large for its
/// cells to have readers of their own, read by a constant and by a variable
/// index, or a store into that cell from an `always @*` block a chain of
/// zero delays reaches (§9.4.2.2), with the array's cells packed and not.
#[test]
fn a_ring_ended_by_a_write_from_outside_settles_every_net() {
    let ring = |n: usize, kill: &str| {
        let mut s = format!("wire [{}:0] o;\n", n - 1);
        for i in 0..n {
            s += &format!("  wire r{i}; assign o[{i}] = r{i};\n");
        }
        s += &format!("  assign #(0, 0) r0 = e & ~r{} & ~{kill};\n", n - 1);
        for i in 1..n {
            s += &format!("  assign #(0, 0) r{i} = r{};\n", i - 1);
        }
        s
    };
    let at = |k: &str, what: &str| format!("  always @(x[{k}].s) if (x[{k}].s) {what}\n");
    let cases: Vec<(&str, String, &str, std::ops::Range<u64>)> = vec![
        (
            "write_own_bit",
            "logic [8:0] v; wire [7:0] o = v[7:0];
  initial v[8] = 0;
  assign #(0, 0) v[0] = e & ~v[7] & ~v[8];
  for (g = 1; g < 8; g = g + 1) begin : b
    assign #(0, 0) v[g] = v[g - 1];
  end
"
            .to_string()
                + &at("K - 1", "v[8] = 1;"),
            "00000000",
            60..80,
        ),
        (
            "write_force_net",
            ring(8, "1'b0") + &at("K - 1", "force r7 = 1'b1;"),
            "10000000",
            58..72,
        ),
        (
            "write_force_operand",
            ring(5, "1'b0")
                + "  logic k = 1;\n  initial force r2 = r1 & k;\n"
                + &at("K - 1", "k = 0;"),
            "00011",
            36..52,
        ),
        (
            "write_force_again",
            "wire f; assign #(0, 0) f = 1'b0;\n  ".to_string()
                + &ring(12, "f")
                + &at("K - 1", "force f = 1'b1;")
                + &at("K + 1", "release f;")
                + &at("K + 7", "force f = 1'b1;"),
            "000000000000",
            70..100,
        ),
        (
            "write_memory",
            "logic [7:0] mem [0:131071];
  initial mem[5] = 0;
  "
            .to_string()
                + &ring(5, "mem[5][0]")
                + &at("K - 1", "mem[5] = 1;"),
            "00000",
            40..52,
        ),
        (
            "write_memory_index",
            "logic [7:0] mem [0:131071]; integer a = 5;
  initial mem[5] = 0;
  wire k = mem[a][0];
  "
            .to_string()
                + &ring(5, "k")
                + &at("K - 1", "mem[5] = 1;"),
            "00000",
            40..52,
        ),
        (
            "store_memory",
            "logic [7:0] mem [0:131071];\n  ".to_string()
                + &ring(5, "mem[5][0]")
                + "  always @* mem[5] = {7'b0, x[K - 1].s};\n",
            "00000",
            38..56,
        ),
    ];
    let mut runs: Vec<(String, String, &str, std::ops::Range<u64>, &[(&str, &str)])> = Vec::new();
    for (name, body, want, ks) in cases {
        if body.contains("131071") {
            let unpacked = format!("{name}_unpacked");
            runs.push((
                unpacked,
                body.clone(),
                want,
                ks.clone(),
                &[("XEZIM_PACKED_MEM", "0")],
            ));
        }
        runs.push((name.to_string(), body, want, ks, &[]));
    }
    for (name, body, want, ks, envs) in runs {
        let dir = temp_dir(&name);
        for limit in [8u64, 9] {
            for k in ks.clone() {
                std::fs::write(
                    dir.join("t.sv"),
                    format!(
                        r#"
`timescale 1ns/1ns
module top;
  parameter K = {k};
  logic e = 0;
  genvar g;
  for (g = 0; g < K + 9; g = g + 1) begin : x
    wire s;
    if (g == 0) assign #(0, 0) s = e;
    else assign #(0, 0) s = x[g - 1].s;
  end
  {body}
  initial begin
    #1 e = 1;
    #1 $display("T %b", o);
    $finish;
  end
endmodule
"#
                    ),
                )
                .expect("write source");
                let arg = limit.to_string();
                let (out, _) = run_in_env(&dir, &name, &["--settle-limit", &arg], envs);
                assert_eq!(
                    t_lines(&out),
                    [format!("T {want}")],
                    "{name} {limit} K={k}: {out}"
                );
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Ring `p` stops at the settle limit, and a store into a cell of a large
/// array ends it while it is stopped (§7.4). Once it has settled, a chain
/// of zero-delay hops reaches a process that forces a net of ring `q`,
/// which never ends by itself (§10.6.2). Both settle in the slot, whether
/// the force lands in the rounds the catch-up of the stopped rings gives
/// `q` or after it stopped `q` again (§4.4.2.2).
#[test]
fn a_ring_that_the_catch_up_of_another_ends_settles() {
    let ring = |p: &str, kill: &str| {
        let mut s = format!("wire {p}0, {p}1, {p}2, {p}3, {p}4;\n");
        s += &format!("  wire [4:0] {p}o = {{{p}0, {p}1, {p}2, {p}3, {p}4}};\n");
        s += &format!("  assign #(0, 0) {p}0 = e & ~{p}4{kill};\n");
        for i in 1..5 {
            s += &format!("  assign #(0, 0) {p}{i} = {p}{};\n", i - 1);
        }
        s
    };
    let p = ring("p", " & ~mem[ix][0]");
    let q = ring("q", "");
    let dir = temp_dir("catch_up_ends");
    for limit in [8u64, 9] {
        for k in 42..48 {
            for k2 in [6, 8, 10, 14, 20, 40] {
                std::fs::write(
                    dir.join("t.sv"),
                    format!(
                        r#"
`timescale 1ns/1ns
module top;
  parameter K = {k}, K2 = {k2};
  logic e = 0, k = 0;
  logic [16:0] ix = 5;
  logic [7:0] mem [0:131071];
  initial mem[5] = 0;
  genvar g;
  for (g = 0; g < K + 1; g = g + 1) begin : x
    wire s;
    if (g == 0) assign #(0, 0) s = e;
    else assign #(0, 0) s = x[g - 1].s;
  end
  {p}
  always @(x[K].s) if (x[K].s) begin mem[5] = 1; k = 1; end
  wire z = k & ~|po;
  for (g = 0; g < K2 + 1; g = g + 1) begin : y
    wire s;
    if (g == 0) assign #(0, 0) s = z;
    else assign #(0, 0) s = y[g - 1].s;
  end
  {q}
  always @(y[K2].s) if (y[K2].s) force q0 = 0;
  initial begin
    #1 e = 1;
    #1 $display("T %b %b", po, qo);
    $finish;
  end
endmodule
"#
                    ),
                )
                .expect("write source");
                let arg = limit.to_string();
                let (out, _) = run_in(&dir, "catch_up_ends", &["--settle-limit", &arg]);
                assert_eq!(
                    t_lines(&out),
                    ["T 00000 00000"],
                    "{limit} K={k} K2={k2}: {out}"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A ring that a store into a cell of a large array ends while it is
/// stopped has settled for the regions after the NBA region (§4.4): a
/// deferred assertion reports nothing (§16.4), the action block of a
/// concurrent assertion whose clock edge is in the slot (§16.5, §16.14),
/// `$strobe` and `$monitor` (§21.2.2, §21.2.3) read the settled ring, with
/// the cells packed and not.
#[test]
fn the_regions_after_the_nba_region_see_a_stopped_ring_caught_up() {
    let dir = temp_dir("caught_up_readers");
    for envs in [&[][..], &[("XEZIM_PACKED_MEM", "0")][..]] {
        for limit in [8u64, 9] {
            for k in 40..51 {
                std::fs::write(
                    dir.join("t.sv"),
                    format!(
                        r#"
`timescale 1ns/1ns
module top;
  parameter K = {k};
  logic e = 0, ck = 0;
  logic [16:0] ix = 5;
  logic [7:0] mem [0:131071];
  initial mem[5] = 0;
  genvar g;
  for (g = 0; g < K + 1; g = g + 1) begin : x
    wire s;
    if (g == 0) assign #(0, 0) s = e;
    else assign #(0, 0) s = x[g - 1].s;
  end
  wire r0, r1, r2, r3, r4; wire [4:0] o = {{r0, r1, r2, r3, r4}};
  assign #(0, 0) r0 = e & ~r4 & ~mem[ix][0];
  assign #(0, 0) r1 = r0;
  assign #(0, 0) r2 = r1;
  assign #(0, 0) r3 = r2;
  assign #(0, 0) r4 = r3;
  always @(x[K].s) if (x[K].s) mem[5] = 1;
  always_comb assert #0 (o == 0 || !mem[5][0]) else $display("T deferred %b", o);
  assert property (@(posedge ck) 1'b1) $display("T clocked %b", o);
  initial begin
    #1 e = 1; ck = 1;
    $strobe("T strobe %b", o);
    $monitor("T monitor %0t %b", $time, o);
    #1 $finish;
  end
endmodule
"#
                    ),
                )
                .expect("write source");
                let arg = limit.to_string();
                let (out, _) =
                    run_in_env(&dir, "caught_up_readers", &["--settle-limit", &arg], envs);
                let mut lines = t_lines(&out);
                lines.sort_unstable();
                assert_eq!(
                    lines,
                    ["T clocked 00000", "T monitor 1 00000", "T strobe 00000"],
                    "{envs:?} {limit} K={k}: {out}"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A ring that never ends by itself stops at the settle limit and catches
/// up before the Observed region (§4.4.2.2). A force from the action of a
/// deferred assertion (§16.4), from the action of a concurrent assertion
/// (§16.14) or from a thread after a clocking event (§14.13), in the same
/// slot, ends it (§10.6.2): on a net of the ring, through the operand of a
/// forced expression, or through `uvm_hdl_force` (§35). The ring settles
/// before time moves on, at the settle limits that leave it stopped in a
/// state the force alone does not change.
#[test]
fn a_force_from_a_later_region_ends_a_stopped_ring() {
    let enders = [
        "task kl(); ACT endtask\n  always_comb begin\n    a: assert #0 (!e) else kl();\n  end",
        "initial #1 ck = 1;\n  assert property (@(posedge ck) e) else begin ACT end",
        "clocking cb @(posedge ck); input e; endclocking\n  initial #1 ck = 1;\n  initial begin @(cb); ACT end",
    ];
    let hdl = concat!(
        "import \"DPI-C\" context function int\n",
        "    uvm_hdl_force(string path, logic [1023:0] value);\n  ",
    );
    let kinds = [
        ("force r0 = 0;", "", "T 00000"),
        ("kk = 0;", "initial force r2 = r1 & kk;\n  ", "T 11000"),
        ("void'(uvm_hdl_force(\"top.r0\", 0));", hdl, "T 00000"),
        ("void'(uvm_hdl_force(\"top.r2\", 0));", hdl, "T 11000"),
    ];
    let dir = temp_dir("later_force");
    for ender in enders {
        for (act, pre, want) in kinds {
            std::fs::write(
                dir.join("t.sv"),
                format!(
                    r#"
`timescale 1ns/1ns
module top;
  logic e = 0, kk = 1, ck = 0;
  wire r0, r1, r2, r3, r4;
  wire [4:0] ro = {{r0, r1, r2, r3, r4}};
  assign #(0, 0) r0 = e & ~r4;
  assign #(0, 0) r1 = r0;
  assign #(0, 0) r2 = r1;
  assign #(0, 0) r3 = r2;
  assign #(0, 0) r4 = r3;
  {pre}{}
  initial begin
    #1 e = 1;
    #1 $display("T %b", ro);
    $finish;
  end
endmodule
"#,
                    ender.replace("ACT", act)
                ),
            )
            .expect("write source");
            for limit in (5u64..20).step_by(2) {
                let arg = limit.to_string();
                let (out, _) = run_in(&dir, "later_force", &["--settle-limit", &arg]);
                assert_eq!(t_lines(&out), [want], "{limit} {act} {ender}: {out}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ring `p` never ends, and the net it drives commits in each of its
/// catch-ups, so it catches up as often as a loop may in a slot
/// (§4.4.2.2). Ring `a`, `b`, `c`, that a thread after a clocking event
/// starts in the same slot (§14.13), stops at the settle limit, and a force
/// of `b` to its present value then ends it (§10.6.2). It catches up on
/// its own count: `a` follows `c`.
#[test]
fn a_ring_ended_after_another_used_up_its_catch_ups_settles() {
    let dir = temp_dir("own_catch_ups");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  logic e = 0, f = 0, ck = 0, v;
  wire p, y;
  assign #(0, 0) p = e & ~p;
  assign #(0, 0) y = p;
  wire a, b, c;
  assign #(0, 0) a = f & ~c;
  assign #(0, 0) b = a;
  assign #(0, 0) c = b;
  clocking cb @(posedge ck); endclocking
  initial begin #1 e = 1; ck = 1; end
  initial begin
    @(cb);
    f = 1;
    repeat (40) #0;
    v = b;
    force b = v;
  end
  initial begin
    #2 $display("T %b", a === !c && b === c);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    for limit in 4..13 {
        let arg = limit.to_string();
        let (out, _) = run_in(&dir, "own_catch_ups", &["--settle-limit", &arg]);
        assert_eq!(t_lines(&out), ["T 1"], "{limit}: {out}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A ring that never ends by itself stops at the settle limit at time 0,
/// with a net out of step with the one before it. A force of its first net
/// to its present value at time 5 ends it (§10.6.2): the ring settles in
/// that slot (§4.4.2.2).
#[test]
fn a_force_in_a_later_slot_ends_a_stopped_ring() {
    let dir = temp_dir("later_slot_force");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  logic f = 0, v;
  wire a, b, c;
  assign #(0, 0) a = f & ~c;
  assign #(0, 0) b = a;
  assign #(0, 0) c = b;
  initial begin
    #0 f = 1;
    #5 v = a;
    force a = v;
    #1 $display("T %b", b === a && c === b);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    for limit in 4..13 {
        let arg = limit.to_string();
        let (out, _) = run_in(&dir, "later_slot_force", &["--settle-limit", &arg]);
        assert_eq!(t_lines(&out), ["T 1"], "{limit}: {out}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `a = ctrl[0] & ~a` never ends, and the process its rising edge wakes
/// writes the other bits of `ctrl`, so a net that reaches the loop changes
/// every second round. The loop goes on past the settle limit a bounded
/// number of times for that, and then stops with the warning (§4.4.2.2),
/// long before 100 times the settle limit of rounds.
#[test]
fn a_loop_whose_input_vector_it_keeps_writing_stops() {
    let dir = temp_dir("own_feeder");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  logic [7:0] ctrl = 8'h00;
  integer n = 0;
  wire a;
  assign #(0, 0) a = ctrl[0] & ~a;
  always @(posedge a) begin
    ctrl[7:1] = ctrl[7:1] + 1;
    n = n + 1;
  end
  initial begin
    #1 ctrl[0] = 1;
    #1 $display("T %0d", n);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    for limit in 4..13 {
        let arg = limit.to_string();
        let (out, err) = run_in(&dir, "own_feeder", &["--settle-limit", &arg]);
        let n: u32 = t_lines(&out)
            .first()
            .and_then(|l| l[2..].parse().ok())
            .unwrap_or_else(|| panic!("{limit}: {out}"));
        assert!(n < 4 * limit, "{limit}: {n} rising edges");
        assert_loop_warned("own_feeder", &err, &["a"]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `a = e & ~a` stops at the settle limit, and in its catch-up a forked
/// child ends it (§9.3.2, §4.4.2.2). In a later slot `e` rises again: the
/// loop runs to the settle limit again and warns again, with no count left
/// over from the catch-up.
#[test]
fn a_loop_started_again_in_a_later_slot_runs_to_the_settle_limit() {
    let dir = temp_dir("later_slot_loop");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  logic e = 0, k = 0;
  integer n = 0;
  wire a;
  assign #(0, 0) a = e & ~a;
  always @(a) if (k && !a) fork begin e = 0; end join_none
  always @(a) n = n + 1;
  initial begin
    #1 e = 1;
    #0 k = 1;
    #4 k = 0;
    n = 0;
    #1 e = 1;
    #1 $display("T %0d", n);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    for limit in 4..13 {
        let arg = limit.to_string();
        let (out, err) = run_in(&dir, "later_slot_loop", &["--settle-limit", &arg]);
        let n: u32 = t_lines(&out)
            .first()
            .and_then(|l| l[2..].parse().ok())
            .unwrap_or_else(|| panic!("{limit}: {out}"));
        assert!(n >= limit, "{limit}: {n} changes at time 6");
        assert!(err.contains("exhausted 2 time(s)"), "{limit}: {err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A ring that never ends by itself stops at the settle limit and catches
/// up before the Observed region (§4.4.2.2). A VPI force from a
/// cbReadWriteSynch or a cbNBASynch callback in the same slot ends it, on
/// its first net or on a later one (§38.34, §38.36.2, §10.6.2). The ring
/// settles before time moves on.
#[test]
fn a_vpi_force_ends_a_stopped_ring() {
    let dir = temp_dir("vpi_force");
    std::fs::write(
        dir.join("drv.c"),
        r#"
#include <stdlib.h>
#include <string.h>
#include "vpi_user.h"

static void at(PLI_INT32 (*rtn)(p_cb_data), int reason, PLI_UINT32 when) {
    s_cb_data cb;
    s_vpi_time t = {vpiSimTime, 0, when, 0.0};
    memset(&cb, 0, sizeof cb);
    cb.reason = reason;
    cb.cb_rtn = rtn;
    cb.time = &t;
    vpi_register_cb(&cb);
}

static PLI_INT32 force(p_cb_data cb) {
    s_vpi_value val;
    s_vpi_time t = {vpiSimTime, 0, 0, 0.0};
    (void)cb;
    val.format = vpiIntVal;
    val.value.integer = 0;
    vpi_put_value(vpi_handle_by_name((PLI_BYTE8 *)getenv("RING_NET"), NULL), &val, &t,
                  vpiForceFlag);
    return 0;
}

static PLI_INT32 slot(p_cb_data cb) {
    (void)cb;
    at(force, strcmp(getenv("RING_CB"), "nba") ? cbReadWriteSynch : cbNBASynch, 0);
    return 0;
}

static PLI_INT32 start(p_cb_data cb) {
    (void)cb;
    at(slot, cbAfterDelay, 1);
    return 0;
}

static void boot(void) { at(start, cbStartOfSimulation, 0); }

void (*vlog_startup_routines[])(void) = {boot, 0};
"#,
    )
    .expect("write driver");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  logic e = 0;
  wire r0, r1, r2, r3, r4;
  wire [4:0] ro = {r0, r1, r2, r3, r4};
  assign #(0, 0) r0 = e & ~r4;
  assign #(0, 0) r1 = r0;
  assign #(0, 0) r2 = r1;
  assign #(0, 0) r3 = r2;
  assign #(0, 0) r4 = r3;
  initial begin
    #1 e = 1;
    #1 $display("T %b", ro);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let so = dir.join("drv.so");
    let ok = Command::new("cc")
        .args(["-shared", "-fPIC", "-Wall", "-I"])
        .arg(&include)
        .arg(dir.join("drv.c"))
        .arg("-o")
        .arg(&so)
        .status()
        .expect("run cc")
        .success();
    assert!(ok, "cc failed");
    let so = so.to_str().expect("library path");
    for cb in ["rw", "nba"] {
        for (net, want) in [("top.r0", "T 00000"), ("top.r2", "T 11000")] {
            for limit in (5u64..20).step_by(2) {
                let arg = limit.to_string();
                let (out, _) = run_in_env(
                    &dir,
                    "vpi_force",
                    &["--vpi-lib", so, "--settle-limit", &arg],
                    &[("RING_CB", cb), ("RING_NET", net)],
                );
                assert_eq!(t_lines(&out), [want], "{cb} {net} {limit}: {out}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ring `a`, `b`, `c` never ends by itself and drives `y` through a
/// zero-delay assignment, whose change in each of its catch-ups makes it
/// catch up again, so it uses up its catch-ups in the slot (§4.4.2.2). A
/// force of `b` to its present value from a thread after a clocking event
/// (§14.13), or a change of an operand of the expression forced on `b`
/// (§10.6.2), then ends it, right after the clocking event or after a run
/// of `#0`s, and it settles.
#[test]
fn a_force_on_a_ring_that_used_up_its_catch_ups_ends_it() {
    let kinds = [
        (
            "",
            "v = b;\n    force b = v;",
            "a === !c && b === c && y === c",
        ),
        (
            "initial force b = a & kk;\n  ",
            "kk = 0;",
            "a === 1 && b === 0 && c === 0 && y === 0",
        ),
    ];
    let dir = temp_dir("used_up_force");
    for (pre, act, settled) in kinds {
        for wait in ["", "repeat (40) #0;\n    "] {
            std::fs::write(
                dir.join("t.sv"),
                format!(
                    r#"
`timescale 1ns/1ns
module top;
  logic f = 0, ck = 0, kk = 1, v;
  wire a, b, c, y;
  assign #(0, 0) a = f & ~c;
  assign #(0, 0) b = a;
  assign #(0, 0) c = b;
  assign #(0, 0) y = c;
  {pre}clocking cb @(posedge ck); endclocking
  initial begin #1 f = 1; ck = 1; end
  initial begin
    @(cb);
    {wait}{act}
  end
  initial begin
    #2 $display("T %b", {settled});
    $finish;
  end
endmodule
"#
                ),
            )
            .expect("write source");
            for limit in 4..13 {
                let arg = limit.to_string();
                let (out, _) = run_in(&dir, "used_up_force", &["--settle-limit", &arg]);
                assert_eq!(t_lines(&out), ["T 1"], "{limit} {act} {wait}: {out}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `a = ctrl[0] & ~a` wakes a process that writes the other bits of `ctrl`,
/// and ring `p`, `q`, `r` never ends by itself: both stop in the slot and
/// catch up together, and the writes to `ctrl` make them go round again
/// (§4.4.2.2). A force of `q` to its present value from a thread after a
/// clocking event (§14.13), or a change of an operand of the expression
/// forced on `q` (§10.6.2), then ends the ring, and it settles.
#[test]
fn a_force_on_a_ring_that_caught_up_with_another_ends_it() {
    let kinds = [
        ("", "v = q;\n    force q = v;", "p === !r && q === r"),
        (
            "initial force q = p & kk;\n  ",
            "kk = 0;",
            "p === 1 && q === 0 && r === 0",
        ),
    ];
    let dir = temp_dir("shared_force");
    for (pre, act, settled) in kinds {
        std::fs::write(
            dir.join("t.sv"),
            format!(
                r#"
`timescale 1ns/1ns
module top;
  logic [7:0] ctrl = 8'h00;
  logic e = 0, ck = 0, kk = 1, v;
  wire a;
  assign #(0, 0) a = ctrl[0] & ~a;
  always @(posedge a) ctrl[7:1] = ctrl[7:1] + 1;
  wire p, q, r;
  assign #(0, 0) p = e & ~r;
  assign #(0, 0) q = p;
  assign #(0, 0) r = q;
  {pre}clocking cb @(posedge ck); endclocking
  initial begin #1 ctrl[0] = 1; e = 1; ck = 1; end
  initial begin
    @(cb);
    {act}
  end
  initial begin
    #2 $display("T %b", {settled});
    $finish;
  end
endmodule
"#
            ),
        )
        .expect("write source");
        for limit in 4..13 {
            let arg = limit.to_string();
            let (out, _) = run_in(&dir, "shared_force", &["--settle-limit", &arg]);
            assert_eq!(t_lines(&out), ["T 1"], "{limit} {act}: {out}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `p = e & ~p` stops at the settle limit at time 1 (§4.4.2.2). At each
/// clock after that, a `release` of it with nothing forced, a force of
/// another variable, or a force and release of another variable
/// (§10.6.2) leaves it stopped: the process on its rising edge does not
/// run again, and the run warns once.
#[test]
fn a_force_or_release_elsewhere_leaves_a_stopped_loop_stopped() {
    let dir = temp_dir("elsewhere");
    for act in [
        "release p;",
        "force x = ~x;",
        "begin force x = 1; release x; end",
    ] {
        std::fs::write(
            dir.join("t.sv"),
            format!(
                r#"
`timescale 1ns/1ns
module top;
  logic e = 0, ck = 0, x = 0;
  integer n = 0;
  wire p;
  assign #(0, 0) p = e & ~p;
  always @(posedge p) n = n + 1;
  initial #1 e = 1;
  initial begin #5; forever #5 ck = ~ck; end
  always @(posedge ck) {act}
  initial begin
    #4 $display("T %0d", n);
    #100 $display("T %0d", n);
    $finish;
  end
endmodule
"#
            ),
        )
        .expect("write source");
        for limit in 4..13 {
            let arg = limit.to_string();
            let (out, err) = run_in(&dir, "elsewhere", &["--settle-limit", &arg]);
            let s = t_lines(&out);
            assert_eq!(s.len(), 2, "{limit} {act}: {out}");
            assert_eq!(s[0], s[1], "{limit} {act}: {out}");
            assert!(err.contains("exhausted 1 time(s)"), "{limit} {act}: {err}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ring `a`, `w` runs through an enable on a plain net and never ends while
/// `g` is 1: it stops at the settle limit (§4.4.2.2). In a later slot, or
/// after a clocking event there (§14.13), `g` falls through a write, a
/// force or the release of a force (§10.6.2). `w` stays 0, but the driver
/// of `a` reads it, so `a` follows `f & ~w` and the ring settles.
#[test]
fn a_ring_whose_enable_falls_while_it_is_stopped_settles() {
    let kinds = [
        ("logic g = 1;", "g = 0;"),
        ("logic g = 1;", "force g = 0;"),
        (
            "wire g;\n  assign g = 0;\n  initial force g = 1;",
            "release g;",
        ),
    ];
    let dir = temp_dir("enable_falls");
    for (decl, act) in kinds {
        for when in ["#1", "#3 @(cb)"] {
            std::fs::write(
                dir.join("t.sv"),
                format!(
                    r#"
`timescale 1ns/1ns
module top;
  logic f = 0, ck = 0;
  {decl}
  wire a, w;
  assign #(0, 0) a = f & ~w;
  assign w = g ? a : 0;
  always #5 ck = ~ck;
  clocking cb @(posedge ck); endclocking
  initial begin
    #1 @(posedge ck) f = 1;
    {when} {act}
    #1 $display("T %b", a === 1 && w === 0);
    $finish;
  end
endmodule
"#
                ),
            )
            .expect("write source");
            for limit in 4..13 {
                let arg = limit.to_string();
                let (out, _) = run_in(&dir, "enable_falls", &["--settle-limit", &arg]);
                assert_eq!(t_lines(&out), ["T 1"], "{limit} {act} {when}: {out}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ring `a`, `b`, `c` runs through the expression forced on `b` and never
/// ends: it stops at the settle limit (§4.4.2.2). After a clocking event in
/// that slot or a later one (§14.13), a force that replaces that force with
/// `b`'s present value, or with an expression of another variable, or a
/// release that gives `b` back to its driver (§10.6.2), ends it, and `c`
/// follows `b`.
#[test]
fn an_override_replaced_or_lifted_on_a_stopped_ring_ends_it() {
    let kinds = [
        ("v = b;\n    force b = v;", "a === (f & ~c) && c === b"),
        (
            "if (b) force b = k; else force b = ~k;",
            "a === (f & ~c) && c === b",
        ),
        ("release b;", "a === (f & ~c) && b === 0 && c === b"),
    ];
    let dir = temp_dir("override_replaced");
    for (act, settled) in kinds {
        for when in ["", "#3 "] {
            std::fs::write(
                dir.join("t.sv"),
                format!(
                    r#"
`timescale 1ns/1ns
module top;
  logic f = 0, ck = 0, k = 1, v;
  wire a, b, c;
  assign #(0, 0) a = f & ~c;
  assign #(0, 0) b = 0;
  assign #(0, 0) c = b;
  always #5 ck = ~ck;
  clocking cb @(posedge ck); endclocking
  initial begin
    force b = a;
    #1 @(posedge ck) f = 1;
    {when}@(cb);
    {act}
    #1 $display("T %b", {settled});
    $finish;
  end
endmodule
"#
                ),
            )
            .expect("write source");
            for limit in 4..13 {
                let arg = limit.to_string();
                let (out, _) = run_in(&dir, "override_replaced", &["--settle-limit", &arg]);
                assert_eq!(t_lines(&out), ["T 1"], "{limit} {act} {when}: {out}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A loop that never ends stops at the settle limit although it causes
/// writes each time round that do not reach what it reads: a process it
/// wakes writing a variable nothing reads, a cell of another large array,
/// another cell of the one it reads, or other bits of the loop's own
/// vector; a force following one of its nets, or of a cell of the array it
/// reads (§10.6.2); comb logic writing a cell of another large array, or
/// another cell of the one it reads. Its nets change a few times the
/// settle limit at most, and follow the enable when it falls.
#[test]
fn a_loop_that_never_ends_stops_despite_the_writes_it_causes() {
    let ring = |kill: &str| {
        let mut s = String::from("wire [4:0] o;\n");
        for i in 0..5 {
            s += &format!("  wire r{i}; assign o[{i}] = r{i};\n");
        }
        s += &format!("  assign #(0, 0) r0 = e & ~r4 & ~{kill};\n");
        for i in 1..5 {
            s += &format!("  assign #(0, 0) r{i} = r{};\n", i - 1);
        }
        s
    };
    let mem = "logic [7:0] mem [0:131071];\n  initial mem[5] = 0;\n  ";
    let cases: Vec<(&str, String)> = vec![
        (
            "causes_count",
            format!("{mem}{}  always @(r0) cnt = cnt + 1;\n", ring("mem[5][0]")),
        ),
        (
            "causes_count_wire",
            format!(
                "{mem}wire q = mem[5][0];\n  {}  always @(r0) cnt = cnt + 1;\n",
                ring("q")
            ),
        ),
        (
            "causes_memory_log",
            format!(
                "{mem}logic [7:0] other [0:131071];\n  initial other[1] = 0;\n  {}  always @(r0) other[1] = other[1] + 1;\n",
                ring("mem[5][0]")
            ),
        ),
        (
            "causes_memory_other_cell",
            format!(
                "{mem}initial mem[9] = 0;\n  {}  always @(r0) mem[9] = mem[9] + 1;\n",
                ring("mem[5][0]")
            ),
        ),
        (
            "causes_other_bits",
            "logic [15:0] v; wire [4:0] o = v[4:0];
  initial v[15:5] = 0;
  assign #(0, 0) v[0] = e & ~v[4];
  for (g = 1; g < 5; g = g + 1) begin : b
    assign #(0, 0) v[g] = v[g - 1];
  end
  always @(v[0]) v[15:8] = v[15:8] + 1;
"
            .to_string(),
        ),
        (
            "causes_force_refresh",
            format!("{}  initial force r2 = r1;\n", ring("1'b0")),
        ),
        (
            "causes_forced_cell",
            format!(
                "{mem}{}  initial #0 force mem[5] = {{7'b0, r1}};\n",
                ring("mem[5][1]")
            ),
        ),
        (
            "causes_comb_memory",
            format!(
                "{mem}logic [7:0] m2 [0:131071];\n  {}  always_comb m2[3] = {{7'b0, r2}};\n",
                ring("mem[5][0]")
            ),
        ),
        (
            "causes_comb_memory_cell",
            format!(
                "{mem}{}  always @* mem[9] = {{7'b0, r2}};\n",
                ring("mem[5][0]")
            ),
        ),
    ];
    let limit = 40;
    let arg = limit.to_string();
    for (name, body) in cases {
        let dir = temp_dir(name);
        std::fs::write(
            dir.join("t.sv"),
            format!(
                r#"
`timescale 1ns/1ns
module top;
  logic e = 0;
  int unsigned cnt = 0;
  genvar g;
  {body}
  always @(o[0]) $display("C");
  initial begin
    #1 e = 1;
    #1 e = 0;
    #1 $display("T %b", o);
    $finish;
  end
endmodule
"#
            ),
        )
        .expect("write source");
        let packed: &[(&str, &str)] = &[];
        let unpacked: &[(&str, &str)] = &[("XEZIM_PACKED_MEM", "0")];
        let envs = if body.contains("131071") {
            vec![packed, unpacked]
        } else {
            vec![packed]
        };
        for env in envs {
            let (out, _) = run_in_env(&dir, name, &["--settle-limit", &arg], env);
            let changes = out.lines().filter(|l| *l == "C").count();
            assert_eq!(t_lines(&out), ["T 00000"], "{name} {env:?}: {out}");
            assert!(
                changes < 3 * limit,
                "{name} {env:?}: r0 changed {changes} times, settle limit {limit}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The nets a loop does not drive keep changing after the loop stops at
/// the settle limit: an update queued later in the slot, after the
/// nonblocking assignments commit, and the update it causes.
#[test]
fn a_zero_delay_loop_stops_only_its_own_nets() {
    let (out, err) = run(
        "others",
        r#"
`timescale 1ns/1ns
module top;
  logic e = 0, ck = 0; logic [7:0] d = 1, q = 0; wire a; wire [7:0] y, z, qy, qz;
  assign #(0, 0) a = e ? ~a : 1'b0;
  assign #(0, 0) y = d;
  assign #(0, 0) z = y + 1;
  assign #(0, 0) qy = q;
  assign #(0, 0) qz = qy + 1;
  always @(posedge ck) q <= d;
  initial begin
    #1 $display("T y=%0d z=%0d qy=%0d qz=%0d", y, z, qy, qz);
    d = 9; ck = 1; e = 1;
    #1 $display("T y=%0d z=%0d q=%0d qy=%0d qz=%0d", y, z, q, qy, qz);
    ck = 0;
    #1 e = 0;
    #1 $display("T y=%0d z=%0d q=%0d qy=%0d qz=%0d a=%b", y, z, q, qy, qz, a);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        t_lines(&out),
        [
            "T y=1 z=2 qy=0 qz=1",
            "T y=9 z=10 q=9 qy=9 qz=10",
            "T y=9 z=10 q=9 qy=9 qz=10 a=0"
        ],
        "{out}"
    );
    assert_loop_warned("others", &err, &["a"]);
}

/// A test loop changes zero-delay nets many more times in one slot than
/// the settle limit, waiting with `#0` after each change: the nets follow
/// every change, with no warning.
#[test]
fn a_long_loop_waiting_with_zero_delays_is_followed_to_its_end() {
    let (out, err) = run(
        "waits",
        r#"
`timescale 1ns/1ns
module top;
  logic [15:0] x = 0; wire [15:0] y, w; wire p; int bad = 0;
  assign #(0, 0) y = x;
  assign #(0, 0) w = y + 1;
  assign #(0, 0) p = ^x;
  initial begin
    #1;
    for (int k = 1; k <= 1500; k++) begin
      x = k; #0; #0;
      if (y !== x || w !== x + 16'd1 || p !== ^x) bad++;
    end
    $display("T x=%0d y=%0d w=%0d bad=%0d", x, y, w, bad);
    x = 7;
    #1 $display("T x=%0d y=%0d w=%0d p=%b", x, y, w, p);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        t_lines(&out),
        ["T x=1500 y=1500 w=1501 bad=0", "T x=7 y=7 w=8 p=1"],
        "{out}"
    );
    assert!(!err.contains("settle limit"), "{err}");
}

/// A clock through a zero-delay copy, toggled 2400 times in one slot with
/// `#0` waits: every rising edge runs the flop, and its zero-delay output
/// and the process reading it follow.
#[test]
fn a_clock_toggled_with_zero_delay_waits_clocks_every_edge() {
    let (out, err) = run(
        "clock",
        r#"
`timescale 1ns/1ns
module top;
  logic ck = 0; logic [15:0] n = 0, m = 0; wire g; wire [15:0] y; int c = 0;
  assign #(0, 0) g = ck;
  assign #(0, 0) y = n;
  always @(posedge g) begin n <= n + 1; c++; end
  always @(y) m = y;
  initial begin
    #1;
    for (int k = 0; k < 1200; k++) begin ck = 1; #0; #0; ck = 0; #0; #0; end
    $display("T n=%0d c=%0d", n, c);
    #1 $display("T n=%0d y=%0d m=%0d g=%b", n, y, m, g);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        t_lines(&out),
        ["T n=0 c=1200", "T n=1 y=1 m=1 g=0"],
        "{out}"
    );
    assert!(!err.contains("settle limit"), "{err}");
}

/// A relay of nonblocking assignments through a zero-delay net, longer
/// than the settle limit, runs to its end in its slot as it does with no
/// delay.
#[test]
fn a_nonblocking_relay_through_a_zero_delay_runs_to_its_end() {
    let (out, err) = run(
        "relay",
        r#"
`timescale 1ns/1ns
module top;
  logic [15:0] q = 0; wire [15:0] y; int c = 0;
  assign #(0, 0) y = q;
  always @(y) if (y != 0 && y < 3000) begin c++; q <= y + 1; end
  initial begin
    #1 q = 1;
    #1 $display("T c=%0d q=%0d y=%0d", c, q, y);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T c=2999 q=3000 y=3000"], "{out}");
    assert!(!err.contains("settle limit"), "{err}");
}

/// Test loops that wait on zero-delay nets with event and `wait` controls,
/// one through two hops, and a relay of `->>` triggers, each longer than
/// the settle limit, follow every change, with no warning. A zero-delay
/// net's first value comes at time 0 after the processes wait on it, so it
/// is an event (`y3` from x to 0); the relay leaves that one out.
#[test]
fn a_long_loop_waiting_on_zero_delay_nets_is_followed_to_its_end() {
    let (out, err) = run(
        "events",
        r#"
`timescale 1ns/1ns
module top;
  logic [15:0] x1 = 0, x2 = 0, x3 = 0; wire [15:0] y1, y2, w2, y3; int bad = 0, c = 0;
  event ev;
  assign #(0, 0) y1 = x1;
  assign #(0, 0) y2 = x2;
  assign #(0, 0) w2 = y2 + 1;
  assign #(0, 0) y3 = x3;
  initial forever begin
    @(y3);
    if (y3 != 0 && y3 < 3000) begin c++; ->> ev; @(ev); x3 = y3 + 1; end
  end
  initial begin
    #1;
    for (int k = 1; k <= 1500; k++) begin x1 = k; @(y1); if (y1 !== x1) bad++; end
    for (int k = 1; k <= 1500; k++) begin x2 = k; wait (w2 == k + 1); end
    $display("T y1=%0d y2=%0d w2=%0d bad=%0d", y1, y2, w2, bad);
  end
  initial begin
    #1 x3 = 1;
    #1 $display("T c=%0d y3=%0d", c, y3);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        t_lines(&out),
        ["T y1=1500 y2=1500 w2=1501 bad=0", "T c=2999 y3=3000"],
        "{out}"
    );
    assert!(!err.contains("settle limit"), "{err}");
}

/// An oscillator wakes a process whose write another zero-delay net
/// copies: the oscillator still stops at the settle limit, and the copy
/// follows the process.
#[test]
fn an_oscillator_stops_beside_the_process_it_wakes() {
    let (out, err) = run(
        "woken",
        r#"
`timescale 1ns/1ns
module top;
  logic e = 0; wire a; int cnt = 0; wire [31:0] cc;
  assign #(0, 0) a = e ? ~a : 1'b0;
  assign #(0, 0) cc = cnt;
  always @(a) cnt++;
  initial begin
    #1 e = 1;
    #1 e = 0;
    #1 $display("T %0d %0d a=%b", cnt > 0, cc == cnt, a);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T 1 1 a=0"], "{out}");
    assert_loop_warned("woken", &err, &["a"]);
}

/// Processes that the oscillator wakes write a net the oscillator reads:
/// after a `#0`, by a nonblocking assignment, or after an event control.
/// Each write starts the oscillator again, until the slot's late rounds
/// pass 100 times the settle limit: the writes then start it once more at
/// most, and the run goes on.
#[test]
fn an_oscillator_a_process_starts_again_stays_stopped() {
    let event = "initial forever begin @(a); #0; t = ~t; k++; end";
    for (name, process) in [
        ("again_delay", "always @(a) #0 begin t = ~t; k++; end"),
        ("again_nba", "always @(a) begin t <= ~t; k++; end"),
        ("again_event", event),
    ] {
        let src = format!(
            r#"
`timescale 1ns/1ns
module top;
  bit e = 0, t = 0, z = 0; wire a; int k = 0;
  assign #(0, 0) a = e ? ~a ^ (t & z) : 1'b0;
  {process}
  initial begin
    #2 e = 1;
    #1 e = 0;
    #1 $display("T %0d a=%b", k > 0, a);
    $finish;
  end
endmodule
"#
        );
        let (out, err) = run(name, &src);
        assert_eq!(t_lines(&out), ["T 1 a=0"], "{name}: {out}");
        assert_loop_warned(name, &err, &["a"]);
    }
}

/// A write that ends the oscillation in the slot that stopped it, after a
/// process the oscillator wakes has started it again, takes effect, by a
/// blocking or a nonblocking assignment, and a zero-delay copy of the
/// oscillator follows it. So does a ring of two stopped nets and a copy of
/// the ring.
#[test]
fn a_write_that_ends_a_stopped_oscillation_takes_effect() {
    let one = |end: &str| {
        format!(
            r#"
`timescale 1ns/1ns
module top;
  bit c = 0, e = 0, t = 0, z = 0; wire a, b; int k = 0;
  assign #(0, 0) a = e ? ~a ^ (t & z) : c;
  assign #(0, 0) b = a;
  always @(a) #0 begin t = ~t; k++; end
  initial begin
    #2 e = 1;
    repeat (20) #0;
    {end}
    repeat (20) #0;
    $display("T %0d a=%b b=%b", k > 0, a, b);
    #1 $display("T a=%b b=%b", a, b);
    $finish;
  end
endmodule
"#
        )
    };
    let ring = |process: &str, end: &str| {
        format!(
            r#"
`timescale 1ns/1ns
module top;
  bit c = 0, e = 0, t = 0, z = 0; wire a, b, d;
  assign #(0, 0) a = e ? ~b ^ (t & z) : c;
  assign #(0, 0) b = a;
  assign #(0, 0) d = b;
  {process}
  initial begin
    #2 e = 1;
    repeat (20) #0;
    {end}
    repeat (20) #0;
    $display("T a=%b b=%b d=%b", a, b, d);
    #1 $display("T a=%b b=%b d=%b", a, b, d);
    $finish;
  end
endmodule
"#
        )
    };
    let again = "always @(b) #0 t = ~t;";
    // A nonblocking write commits after the `#0` waits: the slot's display
    // comes once it has.
    let (zero, zero_nba) = ("e = 0;", "e <= 0; @(e);");
    let (high, high_nba) = ("c = 1; e = 0;", "c <= 1; e <= 0; @(e);");
    let low = ["T 1 a=0 b=0", "T a=0 b=0"];
    let one_high = ["T 1 a=1 b=1", "T a=1 b=1"];
    let ring_high = ["T a=1 b=1 d=1"; 2];
    for (name, src, want) in [
        ("end_zero", one(zero), low),
        ("end_zero_nba", one(zero_nba), low),
        ("end_one", one(high), one_high),
        ("end_one_nba", one(high_nba), one_high),
        ("end_ring", ring("", high), ring_high),
        ("end_ring_nba", ring("", high_nba), ring_high),
        ("end_ring_again", ring(again, high), ring_high),
        ("end_ring_again_nba", ring(again, high_nba), ring_high),
    ] {
        let (out, err) = run(name, &src);
        assert_eq!(t_lines(&out), want, "{name}: {out}");
        assert!(err.contains("settle limit"), "{name}: no warning:\n{err}");
    }
}

/// A write that ends a stopped ring of two zero-delay nets but leaves the
/// ring's first net as it is: the second net and a copy of the ring follow
/// it, by a blocking or a nonblocking assignment, in the slot and after it.
#[test]
fn a_write_that_leaves_a_stopped_rings_first_net_as_it_is_ends_the_ring() {
    for (name, end) in [("ring_low", "e = 0;"), ("ring_low_nba", "e <= 0; @(e);")] {
        let src = format!(
            r#"
`timescale 1ns/1ns
module top;
  bit e = 0; wire a, b, d;
  assign #(0, 0) a = e & ~b;
  assign #(0, 0) b = a;
  assign #(0, 0) d = b;
  initial begin
    #1 e = 1;
    repeat (4) #0;
    {end}
    repeat (20) #0;
    $display("T a=%b b=%b d=%b", a, b, d);
    #1 $display("T a=%b b=%b d=%b", a, b, d);
    $finish;
  end
endmodule
"#
        );
        let (out, err) = run(name, &src);
        assert_eq!(t_lines(&out), ["T a=0 b=0 d=0"; 2], "{name}: {out}");
        assert_loop_warned(name, &err, &["a", "b"]);
    }
}

/// A serial loader clocks 256 bytes through a zero-delay net in one slot,
/// and a loop then toggles another zero-delay net 6000 times waiting on
/// it: both run to their ends in the slot, though the nets' values repeat.
#[test]
fn long_loops_through_toggled_zero_delay_nets_run_to_their_ends() {
    let (out, err) = run(
        "loader",
        r#"
`timescale 1ns/1ns
module top;
  bit s = 0, sd = 0, c = 0; wire sc, d; logic [7:0] mem [0:255]; logic [7:0] sh;
  int bits = 0, n = 0;
  assign #(0, 0) sc = s;
  assign #(0, 0) d = c;
  always @(posedge sc) begin sh = {sh[6:0], sd}; bits++; end
  task send(input logic [7:0] v);
    for (int k = 7; k >= 0; k--) begin sd = v[k]; s = 1; @(posedge sc); s = 0; @(negedge sc); end
  endtask
  initial begin
    #1;
    for (int j = 0; j < 256; j++) begin send(8'(j * 37)); mem[j] = sh; end
    for (int i = 0; i < 6000; i++) begin c = ~c; @(d); n++; end
  end
  initial begin
    #2 $display("T bits=%0d mem=%h %h n=%0d d=%b", bits, mem[1], mem[255], n, d);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T bits=2048 mem=25 db n=6000 d=0"], "{out}");
    assert!(!err.contains("settle limit"), "{err}");
}

/// An oscillator that the process it wakes starts again runs only its own
/// driver again: an `always_comb` and an `always_latch` reading the
/// oscillator's inputs run when those change, and only then.
#[test]
fn an_oscillator_started_again_runs_only_its_own_driver() {
    let (out, err) = run(
        "comb_runs",
        r#"
`timescale 1ns/1ns
module top;
  bit e = 0, t = 0, z = 0; wire a; int k = 0, nc = 0, nl = 0; logic y, yl;
  assign #(0, 0) a = e ? ~a ^ (t & z) : 1'b0;
  always @(a) #0 begin t = ~t; k++; end
  function automatic void hit(); nc++; endfunction
  always_comb begin y = e; hit(); end
  always_latch if (e) begin yl = z; nl++; end
  initial begin
    #1 e = 1;
    #1 $display("T comb=%0d latch=%0d k=%0d", nc, nl, k > 0);
    e = 0;
    #1 $display("T comb=%0d latch=%0d a=%b", nc, nl, a);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        t_lines(&out),
        ["T comb=2 latch=1 k=1", "T comb=3 latch=1 a=0"],
        "{out}"
    );
    assert_loop_warned("comb_runs", &err, &["a"]);
}

/// A run restored from a checkpoint saved while a ring of zero-delay nets
/// is stopped apart from its drivers ends the ring as the run straight
/// through does, once a write reaches it.
#[test]
fn a_restored_run_ends_a_ring_stopped_before_its_checkpoint() {
    let dir = temp_dir("restore");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  bit e = 0; wire a, b, d;
  assign #(0, 0) a = e & ~b;
  assign #(0, 0) b = a;
  assign #(0, 0) d = b;
  initial begin
    #3 e = 1;
    #4 e = 0;
    #1 $display("T8 a=%b b=%b d=%b", a, b, d);
    #5 $display("T13 a=%b b=%b d=%b", a, b, d);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    let want = ["T8 a=0 b=0 d=0", "T13 a=0 b=0 d=0"];
    for at in ["4ns", "6ns"] {
        let (out, err) = run_in(&dir, "save", &["--save-at", &format!("{at},ck")]);
        assert_eq!(t_lines(&out), want, "{at}: {out}");
        assert_loop_warned("save", &err, &["a", "b"]);
        let (out, _) = run_in(&dir, "restore", &["--restore", "ck"]);
        assert_eq!(t_lines(&out), want, "restored at {at}: {out}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A run restored from a checkpoint saved while a ring is stopped at the
/// settle limit settles as the run straight through does (§4.4.2.2): a
/// ring through an enable on a plain net whose enable falls after the
/// restore, and a ring through the expression forced on one of its nets
/// that a release after the restore gives back to its driver (§10.6.2).
#[test]
fn a_restored_run_ends_a_ring_through_an_enable_or_a_force() {
    let kinds = [
        (
            "logic g = 1;\n  wire a, w;\n  assign #(0, 0) a = f & ~w;\n  assign w = g ? a : 0;",
            "",
            "g = 0;",
            "a === 1 && w === 0",
        ),
        (
            "wire a, b, c;\n  assign #(0, 0) a = f & ~c;\n  assign #(0, 0) b = 0;\n  \
             assign #(0, 0) c = b;",
            "force b = a;\n    ",
            "release b;",
            "a === (f & ~c) && b === 0 && c === b",
        ),
    ];
    let dir = temp_dir("restore_ends");
    for (decl, pre, act, settled) in kinds {
        std::fs::write(
            dir.join("t.sv"),
            format!(
                r#"
`timescale 1ns/1ns
module top;
  logic f = 0, ck = 0;
  {decl}
  always #5 ck = ~ck;
  initial begin
    {pre}#1 @(posedge ck) f = 1;
    #8 {act}
    #1 $display("T %b", {settled});
    $finish;
  end
endmodule
"#
            ),
        )
        .expect("write source");
        for limit in 4..13 {
            let arg = limit.to_string();
            let (out, _) = run_in(
                &dir,
                "save",
                &["--settle-limit", &arg, "--save-at", "8ns,ck"],
            );
            assert_eq!(t_lines(&out), ["T 1"], "{limit} {act}: {out}");
            let (out, _) = run_in(
                &dir,
                "restore",
                &["--settle-limit", &arg, "--restore", "ck"],
            );
            assert_eq!(t_lines(&out), ["T 1"], "restored {limit} {act}: {out}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ring `a`, `w` runs through an enable that is a bit of a cell of a large
/// array, one-dimensional or two, read through variable indices: it stops
/// at the settle limit (§4.4.2.2), and once a write to the cell makes the
/// enable fall in a later slot, `a` follows `f & ~w` and the ring settles.
#[test]
fn a_ring_whose_enable_in_a_large_array_falls_settles() {
    let kinds = [
        (
            "logic [7:0] g [200000];\n  int i = 77;\n  initial foreach (g[x]) g[x] = 1;",
            "g[i][0]",
            "g[77] = 0;",
        ),
        (
            "logic [7:0] g [64][64];\n  int i = 3, j = 9;\n  \
             initial foreach (g[x, y]) g[x][y] = 1;",
            "g[i][j][0]",
            "g[3][9] = 0;",
        ),
    ];
    let dir = temp_dir("array_enable");
    for (decl, enable, act) in kinds {
        std::fs::write(
            dir.join("t.sv"),
            format!(
                r#"
`timescale 1ns/1ns
module top;
  logic f = 0, ck = 0;
  {decl}
  wire a, w;
  assign #(0, 0) a = f & ~w;
  assign w = {enable} ? a : 0;
  always #5 ck = ~ck;
  initial begin
    #1 @(posedge ck) f = 1;
    #8 {act}
    #1 $display("T %b", a === 1 && w === 0);
    $finish;
  end
endmodule
"#
            ),
        )
        .expect("write source");
        for limit in 4..13 {
            let arg = limit.to_string();
            let (out, _) = run_in(&dir, "array_enable", &["--settle-limit", &arg]);
            assert_eq!(t_lines(&out), ["T 1"], "{limit} {enable}: {out}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ring `a`, `w` runs through an enable that is a bit of a cell of a large
/// array, which a comb driver writes: a continuous assignment to the cell,
/// an `always_comb` that writes every cell of a 64 by 64 array, or the
/// assignment of a whole array. It stops at the settle limit (§4.4.2.2),
/// and once the driver makes the enable fall in a later slot, `a` follows
/// `f & ~w` and the ring settles.
#[test]
fn a_ring_whose_enable_a_comb_driver_writes_in_a_large_array_settles() {
    let kinds = [
        (
            "logic [7:0] g [200000];\n  logic h = 1;\n  int i = 77;\n  \
             assign g[77] = {7'b0, h};",
            "g[i][0]",
            "h = 0;",
        ),
        (
            "logic [7:0] g [64][64];\n  logic h = 1;\n  int i = 3, j = 9;\n  \
             always_comb\n    for (int k = 0; k < 64; k++)\n      \
             for (int m = 0; m < 64; m++) g[k][m] = {7'b0, h};",
            "g[i][j][0]",
            "h = 0;",
        ),
        (
            "logic [7:0] g [200000];\n  logic [7:0] s [200000];\n  int i = 77;\n  \
             initial foreach (s[x]) s[x] = 1;\n  assign g = s;",
            "g[i][0]",
            "s[77] = 0;",
        ),
    ];
    let dir = temp_dir("comb_array_enable");
    for (decl, enable, act) in kinds {
        std::fs::write(
            dir.join("t.sv"),
            format!(
                r#"
`timescale 1ns/1ns
module top;
  logic f = 0, ck = 0;
  {decl}
  wire a, w;
  assign #(0, 0) a = f & ~w;
  assign w = {enable} ? a : 0;
  always #5 ck = ~ck;
  initial begin
    #1 @(posedge ck) f = 1;
    #8 {act}
    #1 $display("T %b", a === 1 && w === 0);
    $finish;
  end
endmodule
"#
            ),
        )
        .expect("write source");
        for limit in 4..13 {
            let arg = limit.to_string();
            let (out, _) = run_in(&dir, "comb_array_enable", &["--settle-limit", &arg]);
            assert_eq!(t_lines(&out), ["T 1"], "{limit} {decl}: {out}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ring `a`, `w` runs through an enable that is a bit of an element of a
/// queue, a dynamic array or an associative array (§7.5, §7.8, §7.10),
/// read through a variable index: once a write to the element makes the
/// enable fall in a later slot, the ring settles, in a run restored from a
/// checkpoint saved while it was stopped too.
#[test]
fn a_ring_whose_enable_in_a_queue_or_dynamic_array_falls_settles() {
    let kinds = [
        (
            "logic [7:0] g [$];\n  int i = 7;\n  \
             initial for (int x = 0; x < 20; x++) g.push_back(1);",
            "g[7] = 0;",
        ),
        (
            "logic [7:0] g [];\n  int i = 7;\n  \
             initial begin\n    g = new[2000];\n    foreach (g[x]) g[x] = 1;\n  end",
            "g[7] = 0;",
        ),
        (
            "logic [7:0] g [int];\n  int i = 7;\n  \
             initial for (int x = 0; x < 20; x++) g[x] = 1;",
            "g[7] = 0;",
        ),
    ];
    let dir = temp_dir("queue_enable");
    for (decl, act) in kinds {
        std::fs::write(
            dir.join("t.sv"),
            format!(
                r#"
`timescale 1ns/1ns
module top;
  logic f = 0, ck = 0;
  {decl}
  wire a, w;
  assign #(0, 0) a = f & ~w;
  assign w = g[i][0] ? a : 0;
  always #5 ck = ~ck;
  initial begin
    #1 @(posedge ck) f = 1;
    #8 {act}
    #1 $display("T %b", a === 1 && w === 0);
    $finish;
  end
endmodule
"#
            ),
        )
        .expect("write source");
        for limit in 4..13 {
            let arg = limit.to_string();
            let (out, _) = run_in(
                &dir,
                "save",
                &["--settle-limit", &arg, "--save-at", "8ns,ck"],
            );
            assert_eq!(t_lines(&out), ["T 1"], "{limit} {decl}: {out}");
            let (out, _) = run_in(
                &dir,
                "restore",
                &["--settle-limit", &arg, "--restore", "ck"],
            );
            assert_eq!(t_lines(&out), ["T 1"], "restored {limit} {decl}: {out}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Ring `a`, `w` runs through an enable that is a bit of a cell of a static
/// array of a class (§8.9), read through a variable or a constant index:
/// once a write to the cell, from a statement or a static task, makes the
/// enable fall in a later slot, the ring settles.
#[test]
fn a_ring_whose_enable_in_a_static_class_array_falls_settles() {
    let kinds = [
        (
            "class C;\n    static logic [7:0] S [20];\n  endclass\n  int i = 7;",
            "C::S[i][0]",
            "C::S[7] = 0;",
        ),
        (
            "class C;\n    static logic [7:0] S [20];\n  endclass",
            "C::S[7][0]",
            "C::S[7] = 0;",
        ),
        (
            "class C;\n    static logic [7:0] S [20];\n    \
             static task z();\n      S[7] = 0;\n    endtask\n  endclass\n  int i = 7;",
            "C::S[i][0]",
            "C::z();",
        ),
    ];
    let dir = temp_dir("static_array_enable");
    for (decl, enable, act) in kinds {
        std::fs::write(
            dir.join("t.sv"),
            format!(
                r#"
`timescale 1ns/1ns
module top;
  logic f = 0, ck = 0;
  {decl}
  initial foreach (C::S[x]) C::S[x] = 1;
  wire a, w;
  assign #(0, 0) a = f & ~w;
  assign w = {enable} ? a : 0;
  always #5 ck = ~ck;
  initial begin
    #1 @(posedge ck) f = 1;
    #8 {act}
    #1 $display("T %b", a === 1 && w === 0);
    $finish;
  end
endmodule
"#
            ),
        )
        .expect("write source");
        for limit in 4..13 {
            let arg = limit.to_string();
            let (out, _) = run_in(&dir, "static_array_enable", &["--settle-limit", &arg]);
            assert_eq!(t_lines(&out), ["T 1"], "{limit} {enable} {act}: {out}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A write that ends the oscillation after the slot's late rounds have
/// passed 100 times the settle limit takes effect at once, though the
/// loop's own writes no longer start it again. With no such write the loop
/// stays stopped in the slots after, until a change reaches it.
#[test]
fn a_write_after_the_slots_rounds_saturate_takes_effect() {
    for end in ["c = 0; e = 0;", "c = 1; e = 0;", ""] {
        let name = format!("late_end_{}", end.len());
        let dir = temp_dir(&name);
        std::fs::write(
            dir.join("t.sv"),
            format!(
                r#"
`timescale 1ns/1ns
module top;
  bit c = 0, e = 0, t = 0, z = 0; wire a, b; int n = 0;
  assign #(0, 0) a = e ? ~a ^ (t & z) : c;
  assign #(0, 0) b = a;
  always @(a) #0 t = ~t;
  always @(a) if ($time > 1) n++;
  initial #2 z = 0;
  initial begin
    #1 e = 1;
    for (int i = 0; i < 4000; i++) begin t = ~t; #0; end
    {end}
    repeat (20) #0;
    $display("T a=%b b=%b", a, b);
    #2 $display("T a=%b b=%b n=%0d", a, b, n);
    $finish;
  end
endmodule
"#
            ),
        )
        .expect("write source");
        let (out, err) = run_in(&dir, &name, &["--settle-limit", "20"]);
        let _ = std::fs::remove_dir_all(&dir);
        let ends: &[char] = match end {
            "c = 0; e = 0;" => &['0'],
            "c = 1; e = 0;" => &['1'],
            _ => &['0', '1'],
        };
        let wants: Vec<Vec<String>> = ends
            .iter()
            .map(|v| vec![format!("T a={v} b={v}"), format!("T a={v} b={v} n=0")])
            .collect();
        let lines: Vec<String> = t_lines(&out).into_iter().map(String::from).collect();
        assert!(wants.contains(&lines), "{name}: {out}");
        assert_loop_warned(&name, &err, &["a"]);
    }
}

/// A loop through a process that toggles a zero-delay net past the slot's
/// bound, and a serial loader clocking 200 bytes through one: the nets the
/// bound stopped run their drivers again before time moves on, so their
/// copies are right after the slot and the loader goes on after it.
#[test]
fn nets_a_saturated_slot_stopped_follow_their_drivers_after_it() {
    let dir = temp_dir("stale");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  bit t = 0, s = 0, sd = 0; wire q, q2, sc; logic [7:0] sh; int bits = 0, got = 0;
  assign #(0, 0) q = t;
  assign #(0, 0) q2 = q;
  assign #(0, 0) sc = s;
  always @(posedge sc) begin sh = {sh[6:0], sd}; bits++; end
  task send(input logic [7:0] v);
    for (int k = 7; k >= 0; k--) begin sd = v[k]; s = 1; @(posedge sc); s = 0; @(negedge sc); end
  endtask
  initial begin
    #1 for (int i = 0; i < 3001; i++) begin t = ~t; #0; #0; end
    #1 $display("T t=%b q=%b q2=%b", t, q, q2);
    t = 0;
    #1 $display("T t=%b q=%b q2=%b", t, q, q2);
    #7 for (int j = 0; j < 200; j++) begin send(8'(j * 37)); got++; end
  end
  initial begin
    #11 $display("T got=%0d", got);
    #1 $display("T got=%0d bits=%0d sh=%h", got, bits, sh);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    let (out, err) = run_in(&dir, "stale", &["--settle-limit", "20"]);
    let _ = std::fs::remove_dir_all(&dir);
    let lines = t_lines(&out);
    assert_eq!(lines.len(), 4, "{out}");
    assert_eq!(lines[..2], ["T t=1 q=1 q2=1", "T t=0 q=0 q2=0"], "{out}");
    assert_eq!(lines[3], "T got=200 bits=1600 sh=c3", "{out}");
    assert!(err.contains("settle limit"), "no warning:\n{err}");
}

/// A ring of zero-delay nets fed by an element of a large array with a
/// run-time index stops, and follows the element once it falls.
#[test]
fn a_ring_fed_by_an_array_with_a_run_time_index_follows_it() {
    let (out, err) = run(
        "array_fed",
        r#"
`timescale 1ns/1ns
module top;
  logic [7:0] m [0:299]; int idx = 5; wire a, b, c;
  assign #(0, 0) a = m[idx][0] & ~b;
  assign #(0, 0) b = a;
  assign #(0, 0) c = b;
  initial begin
    for (int i = 0; i < 300; i++) m[i] = 0;
    #1 m[5] = 1;
    #1 m[5] = 0;
    #1 $display("T a=%b b=%b c=%b", a, b, c);
    #5 $display("T a=%b b=%b c=%b", a, b, c);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T a=0 b=0 c=0"; 2], "{out}");
    assert_loop_warned("array_fed", &err, &["a", "b"]);
}

/// Stopped oscillators that a clock reaches, through a gate and through an
/// `always_comb`, without changing their inputs stay stopped.
#[test]
fn a_stopped_oscillator_stays_stopped_while_its_inputs_hold() {
    let (out, err) = run(
        "inputs_hold",
        r#"
`timescale 1ns/1ns
module top;
  bit e = 0, clk = 0, off = 0; wire g, a, a2; logic sel, other; int n = 0;
  assign g = clk & off;
  assign #(0, 0) a = (e | g) & ~a;
  always_comb begin sel = e; other = clk; end
  assign #(0, 0) a2 = sel & ~a2;
  always @(a or a2) n++;
  initial begin
    #1 e = 1;
    #1 $display("T %0d", n > 0);
    n = 0;
    repeat (200) #1 clk = ~clk;
    #1 $display("T n=%0d", n);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T 1", "T n=0"], "{out}");
    assert_loop_warned("inputs_hold", &err, &["a", "a2"]);
}

/// A bit that stops oscillating, its input started again: an `always_comb`
/// writing another bit of the vector does not run again.
#[test]
fn a_stopped_bit_runs_only_its_own_zero_delay_driver() {
    let (out, err) = run(
        "own_bit",
        r#"
`timescale 1ns/1ns
module top;
  bit e = 0, z = 0; logic [2:0] v; int nc = 0; wire c;
  function automatic void hit(); nc++; endfunction
  assign #(0, 0) v[0] = e & ~v[0];
  always_comb begin v[1] = z; hit(); end
  assign v[2] = z;
  assign #(0, 0) c = v[0];
  initial begin
    #1 nc = 0;
    repeat (10) begin e = 1; #1 e = 0; #1; end
    $display("T v=%b c=%b nc=%0d", v, c, nc);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T v=000 c=0 nc=0"], "{out}");
    assert_loop_warned("own_bit", &err, &["v"]);
}

/// A ripple through 100 bits of one vector and through an adder's carry,
/// each bit a zero-delay hop, runs to its end past a settle limit of 20,
/// though a carry bit changes twice; a loop between two bits of a vector
/// still stops.
#[test]
fn a_ripple_through_one_vector_runs_to_its_end() {
    let dir = temp_dir("ripple");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  localparam N = 100;
  bit c0 = 0; wire [N:0] c; assign c[0] = c0;
  for (genvar i = 0; i < N; i++) assign #(0, 0) c[i+1] = c[i];
  logic [N-1:0] x = 0, y = 0; wire [N:0] k; wire [N-1:0] s;
  assign #(0, 0) k[0] = 1'b1;
  for (genvar i = 0; i < N; i++) begin
    assign #(0, 0) s[i] = x[i] ^ y[i] ^ k[i];
    assign #(0, 0) k[i+1] = (x[i] & y[i]) | (k[i] & (x[i] ^ y[i]));
  end
  bit e = 0; wire [3:0] r; int n = 0;
  assign #(0, 0) r[0] = e & ~r[1];
  assign #(0, 0) r[1] = r[0];
  always @(r) n++;
  initial begin
    #1 c0 = 1; x = '1;
    #1 $display("T c=%b%b k=%b s=%0d", c[1], c[N], k[N], s == '0);
    c0 = 0; e = 1;
    #1 $display("T c=%b%b loop=%0d", c[1], c[N], n > 0 && n < 200);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    let (out, err) = run_in(&dir, "ripple", &["--settle-limit", "20"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&out), ["T c=11 k=1 s=1", "T c=00 loop=1"], "{out}");
    assert_loop_warned("ripple", &err, &["r"]);
    assert!(
        !err.contains("         c = ") && !err.contains("         k = "),
        "{err}"
    );
}

/// A write in a task ends a loop through a process past the slot's bound,
/// and the settle after the write leaves zero-delay drivers for later: the
/// stopped net still follows it.
#[test]
fn a_write_in_a_task_ends_a_loop_past_the_slots_bound() {
    let (out, err) = run(
        "task_end",
        r#"
`timescale 1ns/1ns
module top;
  bit e = 0, t = 0, z = 0; wire a, b; int k = 0;
  assign #(0, 0) a = e ? ~a ^ (t & z) : 1'b0;
  assign #(0, 0) b = a;
  always @(a) #0 begin t = ~t; k++; end
  task automatic pulse();
    #1 e = 1;
    for (int i = 0; i < 4000; i++) begin t = ~t; #0; end
    e = 0;
    repeat (3) #0;
    $strobe("T a=%b b=%b", a, b);
    #1 $display("T a=%b b=%b", a, b);
  endtask
  initial begin pulse(); pulse(); $finish; end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T a=0 b=0"; 4], "{out}");
    assert!(err.contains("settle limit"), "no warning:\n{err}");
}

/// A forced net on a zero-delay loop: the commits the force holds count, so
/// the loop stops, and the net follows its driver once released.
#[test]
fn a_forced_net_on_a_zero_delay_loop_stops() {
    let (out, err) = run(
        "forced",
        r#"
`timescale 1ns/1ns
module top;
  bit e = 0; wire a, b;
  assign #(0, 0) a = e & ~a;
  assign #(0, 0) b = a;
  initial begin
    #1 e = 1; force a = 1;
    repeat (3) #0;
    $display("T a=%b b=%b", a, b);
    release a;
    #1 e = 0;
    #1 $display("T a=%b b=%b", a, b);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(t_lines(&out), ["T a=1 b=1", "T a=0 b=0"], "{out}");
    assert_loop_warned("forced", &err, &["a"]);
}

/// A ring on a cycle of zero-delay drivers that a process starts and stops
/// many times in one slot, past the slot's bound: its nets have their
/// drivers' values once the slot ends, and a ring left running still ends
/// its slot and warns in no later one.
#[test]
fn a_ring_stopped_past_the_slots_bound_follows_its_drivers_after_it() {
    let dir = temp_dir("ring_stale");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  logic e = 0; wire a, b, c;
  assign #(0, 0) a = e & ~b;
  assign #(0, 0) b = a;
  assign #(0, 0) c = b;
  task pulses;
    for (int i = 0; i < 2000; i++) begin e = 1; repeat (3) #0; e = 0; repeat (6) #0; end
  endtask
  initial begin
    #1 pulses;
    #1 $display("T a=%b b=%b c=%b", a, b, c);
    #5 $display("T a=%b b=%b c=%b", a, b, c);
    pulses;
    e = 1;
    repeat (20) #1;
    $display("T e=%b", e);
    $finish;
  end
endmodule
"#,
    )
    .expect("write source");
    let (out, err) = run_in(&dir, "ring_stale", &["--settle-limit", "10"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        t_lines(&out),
        ["T a=0 b=0 c=0", "T a=0 b=0 c=0", "T e=1"],
        "{out}"
    );
    assert_loop_warned("ring_stale", &err, &["a", "b"]);
    assert!(err.contains("(last at time 7)"), "{err}");
    let hits: u32 = err
        .lines()
        .find_map(|l| {
            l.split("exhausted ")
                .nth(1)?
                .split(' ')
                .next()?
                .parse()
                .ok()
        })
        .unwrap_or(0);
    assert!(hits < 100, "{hits} warnings:\n{err}");
}

/// Past the slot's bound, the nets of a stopped loop catch up in the run's
/// last slot, before the `final` blocks.
#[test]
fn stopped_nets_catch_up_in_the_last_slot() {
    let dir = temp_dir("last_slot");
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  bit t = 0; wire q;
  assign #(0, 0) q = t;
  initial #1 for (int i = 0; i < 3001; i++) begin t = ~t; #0; #0; end
  final $display("T t=%b q=%b", t, q);
endmodule
"#,
    )
    .expect("write source");
    let (out, err) = run_in(&dir, "last_slot", &["--settle-limit", "10"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&out), ["T t=1 q=1"], "{out}");
    assert!(err.contains("settle limit hit"), "no warning:\n{err}");
}

/// Past the slot's bound, stopped nets catch up before time moves on in the
/// scheduler nested in a C call too: an exported task that an imported
/// function calls (§35.8) waits out its delay there, through the slot of
/// the loops and a later one.
#[test]
fn stopped_nets_catch_up_inside_a_delay_entered_from_c() {
    let dir = temp_dir("from_c");
    std::fs::write(
        dir.join("from_c.c"),
        "extern int wait5(void);\nvoid from_c(void) { wait5(); }\n",
    )
    .expect("write C source");
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("include");
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC"]);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let built = cc
        .arg("-I")
        .arg(&include)
        .args(["from_c.c", "-o", "from_c.so"])
        .current_dir(&dir)
        .status()
        .expect("run cc")
        .success();
    assert!(built, "cc failed in {}", dir.display());
    std::fs::write(
        dir.join("t.sv"),
        r#"
`timescale 1ns/1ns
module top;
  logic e = 0; bit t = 0; wire a, b, c, q;
  assign #(0, 0) a = e & ~b;
  assign #(0, 0) b = a;
  assign #(0, 0) c = b;
  assign #(0, 0) q = t;
  task automatic wait5(); #5; endtask
  export "DPI-C" task wait5;
  import "DPI-C" function void from_c();
  initial begin
    #1 from_c();
    $display("T after t=%0t a=%b b=%b c=%b t=%b q=%b", $time, a, b, c, t, q);
  end
  initial #2 begin
    for (int i = 0; i < 2000; i++) begin e = 1; repeat (3) #0; e = 0; repeat (6) #0; end
    for (int i = 0; i < 3001; i++) begin t = ~t; #0; #0; end
  end
  initial #4 $display("T in a=%b b=%b c=%b t=%b q=%b", a, b, c, t, q);
endmodule
"#,
    )
    .expect("write source");
    let lib = dir.join("from_c.so");
    let lib = lib.to_str().expect("library path");
    let (out, err) = run_in(&dir, "from_c", &["--dpi-lib", lib, "--settle-limit", "10"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        t_lines(&out),
        [
            "T in a=0 b=0 c=0 t=1 q=1",
            "T after t=6 a=0 b=0 c=0 t=1 q=1"
        ],
        "{out}"
    );
    assert_loop_warned("from_c", &err, &["a", "b"]);
}
