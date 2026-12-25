//! IEEE 1800-2023 §9.2.2.1, §9.4.1, §12.7, §21.3.1, §20.5: an initial
//! process that replays a timed stimulus — `repeat`/`for` loops around `#`
//! waits, blocking assignments of reals read from a bit-pattern array with
//! `$bitstoreal`, an integer row counter and a `$fwrite`/`$fdisplay` per
//! row — runs as a process FSM by default, with `$bitstoreal`/`$realtobits`
//! and the file writes compiled. It must write the same bytes and keep its
//! place in each time step: every design runs by default and with
//! `XEZIM_PROC_FSM=0` (the AST process), and both must give the lines
//! pinned from the unmodified simulator.

use std::process::Command;

/// Run `src` in a fresh directory; returns the printed text and the
/// contents of `replay.txt` if the design wrote one.
fn run(src: &str, env: &[(&str, &str)]) -> (String, String) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_replay_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("design.sv"), src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache", "design.sv"])
        .current_dir(&dir);
    for v in [
        "XEZIM_JIT",
        "XEZIM_AOT",
        "XEZIM_TWO_STATE",
        "XEZIM_PROC_FSM",
        "XEZIM_PROC_FSM_TS",
        "XEZIM_LEAN_RESUME",
        "XEZIM_REAL_MATH_BYTECODE",
        "XEZIM_EAGER_PROC_SETTLE",
        "XEZIM_PROC_LOOP_STATS",
    ] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let file = std::fs::read_to_string(dir.join("replay.txt")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    (text, file)
}

fn checks(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("CHECK ")).collect()
}

/// The `[PROC-FSM] registered` lines of a `XEZIM_PROC_LOOP_STATS=1` run.
fn registered(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.starts_with("[PROC-FSM] registered"))
        .collect()
}

const REPLAY: &str = r#"
`timescale 1fs/1fs
module top;
  reg [63:0] V [0:15];
  reg [63:0] RUN [0:5];
  real in_v = 0.0, out_v = 0.0, dly = 0.0;
  int k = 0, n = 0, fd = 0;
  always @(in_v) out_v = (in_v == in_v && in_v < 1.0e300 && in_v > -1.0e300) ? out_v * 0.5 + in_v : -1.0;
  initial begin
    for (int i = 0; i < 16; i++) V[i] = $realtobits((i - 5) * 0.37 + i * i * 1.0e-3);
    V[8] = 64'h7ff8000000000000;
    V[9] = 64'hfff0000000000000;
    V[5] = 64'h8000000000000000;
    V[6] = 64'h44b52d02c7e14af6;
    V[7] = 64'bx;
    RUN[0] = 3; RUN[1] = $realtobits(250.5);
    RUN[2] = 2; RUN[3] = $realtobits(0.4);
    RUN[4] = 1; RUN[5] = $realtobits(1000.0);
    fd = $fopen("replay.txt", "w");
    repeat (2) begin
      in_v = $bitstoreal(V[k]);
      $fwrite(fd, "%.9e %.9g %0d\n", $realtime / 1.0e15, out_v, k);
      k++;
    end
    repeat (3) begin
      #2450 in_v = $bitstoreal(V[k % 16]);
      $fwrite(fd, "%.9e %.9g\n", $realtime / 1.0e15, out_v);
      k++;
    end
    repeat (3) begin
      #1000;
      repeat (2) begin
        in_v = $bitstoreal(V[k % 16]);
        $fdisplay(fd, "%+.3f|%12.4e|%-12g|%E|%G|%f|%010.2f|%d|%-+8.1e|", in_v, in_v, in_v, in_v, in_v,
                  out_v, in_v, k, in_v);
        k++;
      end
    end
    for (int r = 0; r < 3; r++) begin
      n = RUN[2 * r];
      dly = $bitstoreal(RUN[2 * r + 1]);
      repeat (n) begin
        #(dly);
        in_v = $bitstoreal(V[k % 16]);
        $fwrite(fd, "%.9e %.9g %h\n", $realtime / 1.0e15, out_v, $realtobits(in_v));
        $fwrite(fd, "  at %t\n", $realtime);
        k++;
      end
    end
    $fclose(fd);
    $display("CHECK done k=%0d t=%0t out=%h", k, $realtime, $realtobits(out_v));
    $finish;
  end
endmodule
"#;

const REPLAY_FILE: &str = r#"0.000000000e+00 0 0
0.000000000e+00 0 1
2.450000000e-12 -1.479
4.900000000e-12 -1.8455
7.350000000e-12 -1.65375
-0.000| -0.0000e+00|-0          |-0.000000E+00|-0|-1.180875|-000000.00|          5|-0.0e+00|
+99999999999999991611392.000|  1.0000e+23|1e+23       |1.000000E+23|1E+23|-1.180875|99999999999999991611392.00|          6|+1.0e+23|
+0.000|  0.0000e+00|0           |0.000000E+00|0|99999999999999991611392.000000|0000000.00|          7|+0.0e+00|
+nan|         nan|nan         |NAN|NAN|99999999999999991611392.000000|       nan|          8|+nan    |
-inf|        -inf|-inf        |-INF|-INF|-1.000000|      -inf|          9|-inf    |
+1.950|  1.9500e+00|1.95        |1.950000E+00|1.95|-1.000000|0000001.95|         10|+2.0e+00|
1.060100000e-11 1.45 4002ba5e353f7ced
  at                10601
1.085200000e-11 3.066 4005df3b645a1cac
  at                10852
1.110300000e-11 4.267 4009083126e978d5
  at                11103
1.110300000e-11 5.2625 400c353f7ced9169
  at                11103
1.110300000e-11 6.15725 400f666666666667
  at                11103
1.210300000e-11 7.003625 bffd99999999999a
  at                12103
"#;

/// §9.4.1, §12.7, §21.3.1, §20.5: the replay shapes — rows at time 0 with
/// no wait, a `repeat` around a literal `#2450` before the assignment, a
/// group of rows sharing one `#1000`, and a run table whose real delay
/// (`#(dly)`, 250.5 rounding to 251, 0.4 rounding to `#0`) comes from
/// `$bitstoreal` — with -0.0, x (reading as 0.0), NaN, -infinity and a
/// large value in the stimulus, and `%e`/`%f`/`%g` in both cases with
/// widths, `0`, `-` and `+` flags and precisions, `%d`, `%h` of
/// `$realtobits` and a `%t` row left to the interpreter. The replay
/// compiles, and writes the pinned file on both paths.
#[test]
fn replay_writes_the_same_file_compiled_and_interpreted() {
    let (text, file) = run(REPLAY, &[("XEZIM_PROC_LOOP_STATS", "1")]);
    let reg = registered(&text);
    assert_eq!(
        reg.len(),
        1,
        "the replay registers as a process FSM:\n{text}"
    );
    // `$fopen`, the `%t` row, `$fclose`, `$display` and `$finish` stay
    // statement fallbacks; every `%e`/`%f`/`%g` row, the bit conversions and
    // the run-table `for` loop around its `repeat` of waits compile.
    assert!(
        reg[0].ends_with(", 5 statement fallbacks)"),
        "only the expected statements fall back:\n{text}"
    );
    assert_eq!(
        checks(&text),
        ["CHECK done k=17 t=12103 out=401c03b645a1cac0"],
        "{text}"
    );
    assert_eq!(file, REPLAY_FILE, "compiled replay");
    let (text, file) = run(
        REPLAY,
        &[("XEZIM_PROC_FSM", "0"), ("XEZIM_PROC_LOOP_STATS", "1")],
    );
    assert!(registered(&text).is_empty(), "{text}");
    assert_eq!(
        checks(&text),
        ["CHECK done k=17 t=12103 out=401c03b645a1cac0"],
        "{text}"
    );
    assert_eq!(file, REPLAY_FILE, "interpreted replay");
    let (_, file) = run(REPLAY, &[("XEZIM_REAL_MATH_BYTECODE", "0")]);
    assert_eq!(file, REPLAY_FILE, "bit conversions on the interpreter");
}

const ORDER: &str = r#"
`timescale 1ns/1ns
module top;
  real in_v = 0.0, y_c, q = 0.0, r = 0.0;
  reg [63:0] V [0:7];
  int k = 0, fd = 32'h8000_0001;
  wire [7:0] code;
  assign y_c = in_v * 2.0;
  assign code = 8'(k);
  always @(in_v) $display("CHECK %0t edge in=%g q=%g y=%g", $time, in_v, q, y_c);
  always @(in_v) q <= in_v;
  always @(code) r = in_v + 100.0;
  // A model process whose own waits end on the stimulus times.
  initial begin
    #5;
    forever begin
      $display("CHECK %0t model in=%g y=%g q=%g r=%g", $time, in_v, y_c, q, r);
      #5;
    end
  end
  initial begin
    @(in_v) $display("CHECK %0t waiter in=%g", $time, in_v);
    #0 $display("CHECK %0t waiter after #0 q=%g", $time, q);
  end
  initial begin
    for (int i = 0; i < 8; i++) V[i] = $realtobits(i * 1.25 + 0.5);
    repeat (4) begin
      #5 in_v = $bitstoreal(V[k]);
      $fwrite(fd, "CHECK %0d replay in=%.3f y=%.3f q=%.3f r=%.3f code=%0d\n", $time, in_v, y_c, q, r, code);
      k++;
    end
    repeat (2) begin
      #5;
      repeat (2) begin
        in_v = $bitstoreal(V[k]);
        $display("CHECK %0t replay2 in=%g y=%g q=%g r=%g", $time, in_v, y_c, q, r);
        k++;
      end
    end
    #1 $finish;
  end
  // Declared after the replay, due at the same times.
  initial repeat (6) begin
    #5 $fdisplay(fd, "CHECK %0d late in=%.3f y=%.3f q=%.3f", $time, in_v, y_c, q);
  end
endmodule
"#;

/// §4.4.2, §4.5, §9.4.1: the replay keeps its place in each time step. A
/// model process whose own `#5` ends on every stimulus time runs before it
/// (declared first) and reads the previous row; the replay's own reads see
/// its write but not yet the continuous assignment of it (`y`) or the NBA
/// (`q`); a process declared after it, due at the same times, sees `y`
/// updated; the edge-triggered printer, the NBA and the `@` waiter with
/// its `#0` follow in the pinned order; rows sharing a time step wake the
/// edge printer once; a `%d` of a net and writes to the standard output
/// descriptor interleave with `$display` as before.
#[test]
fn replay_keeps_its_place_in_the_time_step() {
    let expected = [
        "CHECK 5 model in=0 y=0 q=0 r=100",
        "CHECK 5 replay in=0.500 y=0.000 q=0.000 r=100.000 code=0",
        "CHECK 5 late in=0.500 y=1.000 q=0.000",
        "CHECK 5 edge in=0.5 q=0 y=1",
        "CHECK 5 waiter in=0.5",
        "CHECK 5 waiter after #0 q=0",
        "CHECK 10 model in=0.5 y=1 q=0.5 r=100.5",
        "CHECK 10 replay in=1.750 y=1.000 q=0.500 r=100.500 code=1",
        "CHECK 10 late in=1.750 y=3.500 q=0.500",
        "CHECK 10 edge in=1.75 q=0.5 y=3.5",
        "CHECK 15 model in=1.75 y=3.5 q=1.75 r=101.75",
        "CHECK 15 replay in=3.000 y=3.500 q=1.750 r=101.750 code=2",
        "CHECK 15 late in=3.000 y=6.000 q=1.750",
        "CHECK 15 edge in=3 q=1.75 y=6",
        "CHECK 20 model in=3 y=6 q=3 r=103",
        "CHECK 20 replay in=4.250 y=6.000 q=3.000 r=103.000 code=3",
        "CHECK 20 late in=4.250 y=8.500 q=3.000",
        "CHECK 20 edge in=4.25 q=3 y=8.5",
        "CHECK 25 model in=4.25 y=8.5 q=4.25 r=104.25",
        "CHECK 25 replay2 in=5.5 y=8.5 q=4.25 r=104.25",
        "CHECK 25 replay2 in=6.75 y=8.5 q=4.25 r=104.25",
        "CHECK 25 late in=6.750 y=13.500 q=4.250",
        "CHECK 25 edge in=6.75 q=4.25 y=13.5",
        "CHECK 30 model in=6.75 y=13.5 q=6.75 r=106.75",
        "CHECK 30 replay2 in=8 y=13.5 q=6.75 r=106.75",
        "CHECK 30 replay2 in=9.25 y=13.5 q=6.75 r=106.75",
        "CHECK 30 late in=9.250 y=18.500 q=6.750",
        "CHECK 30 edge in=9.25 q=6.75 y=18.5",
    ];
    let (text, _) = run(ORDER, &[("XEZIM_PROC_LOOP_STATS", "1")]);
    assert_eq!(
        registered(&text).len(),
        2,
        "the waiter and the replay are process FSMs; the model and late loops, which write no real, stay AST processes:\n{text}"
    );
    assert_eq!(checks(&text), expected, "compiled\n{text}");
    let (text, _) = run(ORDER, &[("XEZIM_PROC_FSM", "0")]);
    assert_eq!(checks(&text), expected, "interpreted\n{text}");
}

const GATES: &str = r#"
`timescale 1ns/1ns
primitive inv_u(output o, input i);
  table 0 : 1; 1 : 0; endtable
endprimitive
module top;
  reg b = 0;
  wire nb, ub, ab;
  int k = 0;
  real level = 0.0;
  reg [7:0] V [0:7];
  not g1(nb, b);
  inv_u u1(ub, b);
  assign ab = ~b;
  always @(nb) $display("CHECK %0t nb edge nb=%b", $time, nb);
  initial begin
    for (int i = 0; i < 8; i++) V[i] = 8'(i * 37);
    repeat (6) begin
      #5 b = V[k][0];
      level = k * 0.5;
      $display("CHECK %0t replay b=%b nb=%b ub=%b ab=%b", $time, b, nb, ub, ab);
      b = V[k][1];
      $fwrite(32'h8000_0001, "CHECK %0d replay2 b=%b nb=%b ub=%b ab=%b\n", $time, b, nb, ub, ab);
      k++;
    end
    #1 $finish;
  end
endmodule
"#;

/// §4.5, §28: a gate or UDP reading what the replay writes evaluates
/// inside the writing statement on the AST path, so the replay's next read
/// sees its output and a write-and-restore within one step is a glitch an
/// edge waiter catches. Such a design keeps the replay interpreted.
#[test]
fn replay_feeding_gates_stays_interpreted() {
    let expected = [
        "CHECK 0 nb edge nb=1",
        "CHECK 5 replay b=0 nb=1 ub=1 ab=1",
        "CHECK 5 replay2 b=0 nb=1 ub=1 ab=1",
        "CHECK 10 replay b=1 nb=0 ub=1 ab=1",
        "CHECK 10 replay2 b=0 nb=1 ub=1 ab=1",
        "CHECK 10 nb edge nb=1",
        "CHECK 15 replay b=0 nb=1 ub=1 ab=1",
        "CHECK 15 replay2 b=1 nb=0 ub=1 ab=1",
        "CHECK 15 nb edge nb=0",
        "CHECK 20 replay b=1 nb=0 ub=0 ab=0",
        "CHECK 20 replay2 b=1 nb=0 ub=0 ab=0",
        "CHECK 25 replay b=0 nb=1 ub=0 ab=0",
        "CHECK 25 replay2 b=0 nb=1 ub=0 ab=0",
        "CHECK 25 nb edge nb=1",
        "CHECK 30 replay b=1 nb=0 ub=1 ab=1",
        "CHECK 30 replay2 b=0 nb=1 ub=1 ab=1",
        "CHECK 30 nb edge nb=1",
    ];
    let (text, _) = run(GATES, &[("XEZIM_PROC_LOOP_STATS", "1")]);
    assert!(
        registered(&text).is_empty(),
        "the replay stays an AST process:\n{text}"
    );
    assert_eq!(checks(&text), expected, "{text}");
}

const BIT_CONVERSIONS: &str = r#"
`timescale 1ns/1ns
module top;
  reg [63:0] b = 64'h3ff8000000000000;
  reg [127:0] w = 128'h0;
  reg [31:0] n = 32'd7;
  real r = 0.0, r2 = 0.0, r3 = 0.0;
  reg [63:0] bits = 0;
  always @(b or w or n) begin
    r = $bitstoreal(b);
    r2 = $bitstoreal(w);
    r3 = $bitstoreal(n) + 1.0;
    bits = $realtobits(r * -2.0);
    $display("CHECK %0t r=%g r2=%g r3=%g bits=%h back=%h n2r=%h", $time, r, r2, r3, bits,
             $realtobits($bitstoreal(bits)), $realtobits(n));
  end
  initial begin
    #1 b = 64'hx;
    #1 b = 64'h7ff0000000000000;
    #1 w = {64'h0, 64'hc000000000000000};
    #1 w = {64'h1, 64'h4000000000000000};
    #1 b = 64'h8000000000000001;
    #1 n = 32'hz;
    #1 b = 64'hfff8000000000000;
    #1 $finish;
  end
endmodule
"#;

/// §20.5: `$bitstoreal` and `$realtobits` compiled in an edge block read
/// and give what the interpreter's arms do: x reads as 0.0, a wider
/// operand by its low 64 bits, a negative subnormal, NaN with its sign, a
/// round trip, and the bits of an integer operand converted to real.
#[test]
fn bit_conversions_compiled_match_the_interpreter() {
    let expected = [
        "CHECK 1 r=0 r2=0 r3=1 bits=8000000000000000 back=8000000000000000 n2r=401c000000000000",
        "CHECK 2 r=inf r2=0 r3=1 bits=fff0000000000000 back=fff0000000000000 n2r=401c000000000000",
        "CHECK 3 r=inf r2=-2 r3=1 bits=fff0000000000000 back=fff0000000000000 n2r=401c000000000000",
        "CHECK 4 r=inf r2=2 r3=1 bits=fff0000000000000 back=fff0000000000000 n2r=401c000000000000",
        "CHECK 5 r=-4.94066e-324 r2=2 r3=1 bits=0000000000000002 back=0000000000000002 n2r=401c000000000000",
        "CHECK 6 r=-4.94066e-324 r2=2 r3=1 bits=0000000000000002 back=0000000000000002 n2r=0000000000000000",
        "CHECK 7 r=-nan r2=2 r3=1 bits=fff8000000000000 back=fff8000000000000 n2r=0000000000000000",
    ];
    let (text, _) = run(BIT_CONVERSIONS, &[]);
    assert_eq!(checks(&text), expected, "compiled\n{text}");
    let (text, _) = run(BIT_CONVERSIONS, &[("XEZIM_REAL_MATH_BYTECODE", "0")]);
    assert_eq!(checks(&text), expected, "interpreted\n{text}");
}
