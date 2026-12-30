//! §6.21, §9.3.4: a process loop that reads or writes the static variables
//! of its process's named or unnamed blocks compiles, in an instance, after a
//! delay and in a block nested in the declaring one too. The loop holds each
//! variable in a register, loaded from the variable's cell where the loop
//! starts and stored back where it ends, so a name a block variable hides
//! never reaches the module's, the instance's or the top module's variable
//! of that name: not from a nested block, a `for` variable named like a
//! block variable, or a loop that only reads it. Integral variables are
//! taken (2-state and 4-state, wider than 64 bits, x bits and all); an
//! unpacked array, a real, a variable a called function or task reaches by
//! its hierarchical name, a loop with a delay, a variable of a subroutine
//! and an implicitly static variable with an initializer stay on the
//! interpreter.
//!
//! Every expected line holds in every mode and was the same before these
//! loops compiled. Verilator 5.046 gives the same lines for the first two
//! designs and for the last, and for the kinds except a value with x bits;
//! it does not take the calls of the refused shapes, checked by hand.
//!
//! Compiling a loop looks up only the names the loop uses: the work counter
//! `process_loop_cell_lookups` grows with the number of loops, not with the
//! loops times the block variables of every instance.
use std::path::PathBuf;
use std::process::Command;

/// A named block's own variables have the names of module variables with
/// other contents; a nested block has its own `s`.
const SHADOWS: &str = r#"
// a named block's own variables have the names of module variables with other contents
module sub #(parameter int ID=0);
 int i = 100, s = 7, n = 3; logic [7:0] m [0:63]; logic [7:0] m2 [0:3][0:15];
 initial begin : b
  int i; int s; int n; n = 40;
  for (i = 0; i < n; i++) begin s = s + i; m[i] = s; end
  $display("T %0d.a i=%0d s=%0d n=%0d", ID, i, s, n);
  begin : c int s; int p; for (p = 0; p < 4; p++) for (i = 0; i < 16; i++) begin s = s + 1; m2[p][(i<<1)>>1] = s + p; end
   $display("T %0d.b i=%0d s=%0d bs=%0d", ID, i, s, b.s); end
  while (i < 50) begin i++; s += 2; end
  $display("T %0d.c i=%0d s=%0d", ID, i, s);
 end
 initial #1 $display("T %0d.d i=%0d s=%0d n=%0d m=%0d,%0d m2=%0d,%0d", ID, i, s, n, m[39], m[3], m2[3][15], m2[1][2]);
endmodule
module top; int i = 55, s = 66; sub #(1) u1(); sub #(2) u2();
 initial begin : t for (int k = 0; k < 40; k++) s++; #2 $display("T 0.e i=%0d s=%0d", i, s); end
endmodule
"#;

const SHADOWS_EXPECTED: [&str; 9] = [
    "T 1.a i=40 s=780 n=40",
    "T 1.b i=16 s=64 bs=780",
    "T 1.c i=50 s=848",
    "T 2.a i=40 s=780 n=40",
    "T 2.b i=16 s=64 bs=780",
    "T 2.c i=50 s=848",
    "T 1.d i=100 s=7 n=3 m=12,6 m2=67,20",
    "T 2.d i=100 s=7 n=3 m=12,6 m2=67,20",
    "T 0.e i=55 s=106",
];

/// Loops that only read a named block's own variable; the module and the
/// top module have one of the same name.
const READS: &str = r#"
// a loop that only reads a named block's own variable; the module has one of the same name
module sub #(parameter int ID=0);
 int n = 3, w = 9; logic [7:0] m [0:63]; logic [31:0] y;
 initial begin : b
  int n; int w; n = 40; w = 5;
  for (int p = 0; p < 64; p++) m[p] <= n + p;
  #1 y = 0;
  for (int p = 0; p < 64; p++) y <= w;
  #1 $display("T %0d.a m0=%0d m5=%0d y=%0d", ID, m[0], m[5], y);
 end
 always @(y) begin : c int w; w = 77; for (int p = 0; p < 40; p++) m[p] <= w + p; end
 initial #3 $display("T %0d.b m0=%0d m5=%0d n=%0d w=%0d", ID, m[0], m[5], n, w);
endmodule
module top; int n = 55, w = 66; sub #(1) u1(); sub #(2) u2(); endmodule
"#;

const READS_EXPECTED: [&str; 4] = [
    "T 1.a m0=77 m5=82 y=5",
    "T 2.a m0=77 m5=82 y=5",
    "T 1.b m0=77 m5=82 n=3 w=9",
    "T 2.b m0=77 m5=82 n=3 w=9",
];

const KINDS: &str = r#"
`timescale 1ns/1ps
// Block variables of several types in a loop, a block variable named like
// a module variable, and a for-loop variable named like a block variable.
module top;
  int q = 1, t = 5;
  initial begin : kb
    int q; bit [3:0] nib; logic [99:0] wide; byte sb; longint li; logic [7:0] lx;
    integer ig; bit b1;
    q = 2; wide = 100'h1; lx = 8'h0f; li = -3;
    for (int k = 0; k < 6; k++) begin
      q = q * 3 + k;
      nib = nib + 4'd7;
      wide = (wide << 13) ^ 100'h5;
      sb = sb - 8'd45;
      li = li * -5 + k;
      lx = (k == 3) ? 8'bx0x0_1111 : lx + 1;
      ig = (k == 4) ? 'x : k;
      b1 = ~b1;
    end
    $display("T kinds q=%0d nib=%0d wide=%h sb=%0d li=%0d lx=%b ig=%0d b1=%b", q, nib, wide, sb, li, lx, ig, b1);
    begin : f
      int t;
      t = 10;
      for (int t = 0; t < 3; t++) q = q + t;
      for (int k = 0; k < 3; k++) t = t + k;
      $display("T forlocal q=%0d t=%0d kb.q=%0d", q, t, kb.q);
    end
    while (q > 100) q = q / 2;
    $display("T while q=%0d", q);
  end
  initial #1 $display("T module q=%0d t=%0d kb.q=%0d kb.f.t=%0d", q, t, kb.q, kb.f.t);
endmodule
"#;

const KINDS_EXPECTED: [&str; 4] = [
    "T kinds q=1637 nib=10 wide=00000400a005002801400a005 sb=-14 li=-46440 lx=xxxxxxxx ig=5 b1=0",
    "T forlocal q=1640 t=13 kb.q=1640",
    "T while q=51",
    "T module q=1 t=5 kb.q=51 kb.f.t=13",
];

const REFUSED: &str = r#"
// Block variables a process loop must leave in their cells.
`timescale 1ns/1ps
module rf #(parameter int ID = 0);
  int y = 0, y2 = 0, s = 1000;
  real rsum;
  function automatic int peek();
    return b.s;
  endfunction
  task automatic bump();
    b.s = b.s + 100;
  endtask
  initial begin : b
    int s;
    int arr [0:3];
    real rr;
    int t;
    s = 0;
    for (int k = 0; k < 4; k++) begin s = s + k; y = y * 10 + peek(); end
    $display("T %0d.peek s=%0d y=%0d", ID, s, y);
    for (int k = 0; k < 4; k++) begin s = s + k; y2 = y2 * 10 + b.s; end
    $display("T %0d.hier s=%0d y2=%0d", ID, s, y2);
    for (int k = 0; k < 3; k++) begin s = s + 1; bump(); end
    $display("T %0d.task s=%0d", ID, s);
    for (int k = 0; k < 4; k++) arr[k] = k * 3 + ID;
    $display("T %0d.arr %0d %0d", ID, arr[0], arr[3]);
    rr = 0.25;
    for (int k = 0; k < 4; k++) rr = rr * 2.0;
    $display("T %0d.real %0d", ID, $rtoi(rr * 100.0));
    for (int k = 0; k < 3; k++) begin t = t + k; #1; end
    $display("T %0d.delay t=%0d", ID, t);
  end
  initial #10 $display("T %0d.mod s=%0d", ID, s);
endmodule
module top;
  int s = 77;
  task automatic acc(input int n, output int r);
    static int z;
    for (int k = 0; k < n; k++) z = z + k;
    r = z;
  endtask
  rf #(1) u1 ();
  rf #(2) u2 ();
  initial begin
    int r1, r2;
    acc(4, r1);
    acc(4, r2);
    $display("T acc %0d %0d", r1, r2);
    #11 $display("T top s=%0d", s);
  end
endmodule
"#;

const REFUSED_EXPECTED: [&str; 16] = [
    "T 1.peek s=6 y=136",
    "T 1.hier s=12 y2=6802",
    "T 1.task s=315",
    "T 1.arr 1 10",
    "T 1.real 400",
    "T 2.peek s=6 y=136",
    "T 2.hier s=12 y2=6802",
    "T 2.task s=315",
    "T 2.arr 2 11",
    "T 2.real 400",
    "T acc 6 12",
    "T 1.delay t=3",
    "T 2.delay t=3",
    "T 1.mod s=1000",
    "T 2.mod s=1000",
    "T top s=77",
];

const STATICS: &str = r#"
`timescale 1ns/1ps
// An explicitly static block variable with an initializer is one cell,
// initialized once; an implicitly static one with an initializer is not
// one of the cells a loop holds.
module top;
  int unsigned b [0:7];
  initial for (int i = 0; i < 8; i++) b[i] = i * 7 + 1;
  task automatic twice();
    for (int n = 0; n < 2; n++) begin : blk
      static int unsigned h = 5;
      h = h + 1;
    end
  endtask
  initial begin : p
    static int unsigned h = 5;
    int unsigned u = 1;
    #1;
    for (int i = 0; i < 8; i++) h = h * 3 + b[i];
    for (int i = 0; i < 8; i++) u = u * 5 + b[i];
    $display("T h=%0d u=%0d", h, u);
  end
  initial #2 $display("T p.h=%0d", p.h);
endmodule
"#;

const STATICS_EXPECTED: [&str; 2] = ["T h=47537 u=659165", "T p.h=47537"];

/// Loops that hold a block's variables and call functions that write or read
/// a module variable of the same name or the block's variable by its path,
/// leave the loop early, or store to the variable with a nonblocking
/// assignment.
const CALLS: &str = r#"
`timescale 1ns/1ps
module m #(parameter int ID = 0);
  int s = 1000, t = 7, n = 0;
  int y [0:7];
  function int rd(); return b.s; endfunction
  function int wr(int v); b.s = b.s + v; return b.s; endfunction
  function int ms(int v); s = s + v; return s; endfunction
  function automatic int ma(int v); n = n + v; t = t + n; return t; endfunction
  function automatic int rm(int v); return s * v + t; endfunction
  function automatic int lo(int v);
    int s;
    s = v + 1;
    for (int t = 0; t < 3; t++) s = s + t;
    return s;
  endfunction
  initial begin : b
    int s, t, q;
    s = ID;
    #1;
    for (int k = 0; k < 4; k++) begin s = s + 1; y[k] = rd(); end
    $display("T %0d.rd %0d %0d %0d", ID, s, y[0], y[3]);
    for (int k = 0; k < 4; k++) begin s = s + 1; y[k] = wr(10); end
    $display("T %0d.wr %0d %0d %0d", ID, s, y[0], y[3]);
    for (int k = 0; k < 4; k++) begin s = s + 1; y[k] = ms(3); end
    $display("T %0d.ms %0d %0d %0d", ID, s, y[0], y[3]);
    for (int k = 0; k < 4; k++) begin s = s + 1; t = ma(k); end
    $display("T %0d.ma %0d %0d", ID, s, t);
    for (int k = 0; k < 4; k++) begin s = s + 1; y[k] = rm(t); end
    $display("T %0d.rm %0d %0d %0d", ID, s, y[0], y[3]);
    for (int k = 0; k < 4; k++) begin s = s + 1; t = t + lo(s); end
    $display("T %0d.lo %0d %0d", ID, s, t);
    begin : in
      for (int k = 0; k < 6; k++) begin s = s + k; if (k == 3) disable in; end
      s = 0;
    end
    $display("T %0d.disable %0d", ID, s);
    for (int k = 0; k < 6; k++) begin s = s + k; if (k == 3) break; end
    $display("T %0d.break %0d", ID, s);
    for (int k = 0; k < 6; k++) begin if (k & 1) continue; s = s + k; end
    $display("T %0d.continue %0d", ID, s);
    for (int k = 0; k < 3; k++) begin q <= k; q = 9; end
    $display("T %0d.nba %0d", ID, q);
    #1 $display("T %0d.after %0d s=%0d t=%0d n=%0d", ID, q, m.s, m.t, n);
  end
endmodule
module top;
  m #(1) u1 ();
  m #(2) u2 ();
endmodule
"#;

const CALLS_EXPECTED: [&str; 22] = [
    "T 1.rd 5 2 5",
    "T 1.wr 49 16 49",
    "T 1.ms 53 1003 1012",
    "T 1.ma 57 17",
    "T 1.rm 61 17221 17221",
    "T 1.lo 65 287",
    "T 1.disable 71",
    "T 1.break 77",
    "T 1.continue 83",
    "T 1.nba 9",
    "T 2.rd 6 3 6",
    "T 2.wr 50 17 50",
    "T 2.ms 54 1003 1012",
    "T 2.ma 58 17",
    "T 2.rm 62 17221 17221",
    "T 2.lo 66 291",
    "T 2.disable 72",
    "T 2.break 78",
    "T 2.continue 84",
    "T 2.nba 9",
    "T 1.after 2 s=1012 t=17 n=6",
    "T 2.after 2 s=1012 t=17 n=6",
];
/// The modes every expected line holds in.
const MODES: [&[(&str, &str)]; 5] = [
    &[],
    &[("XEZIM_COMPILE_METHODS", "0")],
    &[("XEZIM_TWO_STATE", "0")],
    &[("XEZIM_JIT", "1")],
    &[("XEZIM_JIT", "1"), ("XEZIM_TWO_STATE", "0")],
];

/// Simulate `design` with `env` set; its stdout and stderr.
fn run(design: &str, tag: &str, env: &[(&str, &str)]) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "xezim_loop_block_vars_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), design).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "-s", "top", "design.sv", "--no-cache"])
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .envs(env.iter().copied())
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// The `T` lines of `text`.
fn t_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T ")).collect()
}

/// The `[PROC-LOOP]` lines of `text` that contain `what`.
fn loops(text: &str, what: &str) -> usize {
    text.lines()
        .filter(|l| l.starts_with("[PROC-LOOP]") && l.contains(what))
        .count()
}

/// Every loop compiles, in both instances. Before, the loops over a named
/// block's variables in an instance stayed on the interpreter
/// (`ident_lookup`, and `blocking_target` for a store indexed by one).
#[test]
fn loops_over_shadowing_block_variables_compile() {
    for (design, tag, expected, n) in [
        (SHADOWS, "shadows", &SHADOWS_EXPECTED[..], 5),
        (READS, "reads", &READS_EXPECTED[..], 4),
        (KINDS, "kinds", &KINDS_EXPECTED[..], 2),
    ] {
        for env in MODES {
            let text = run(design, tag, env);
            assert_eq!(t_lines(&text), expected, "{tag} {env:?}:\n{text}");
            assert_eq!(loops(&text, "compiled=true"), n, "{tag} {env:?}:\n{text}");
            assert_eq!(loops(&text, "compiled=false"), 0, "{tag} {env:?}:\n{text}");
        }
    }
}

/// No loop of the refused shapes compiles.
#[test]
fn loops_the_fast_path_refuses_stay_interpreted() {
    for env in MODES {
        let text = run(REFUSED, "refused", env);
        assert_eq!(t_lines(&text), REFUSED_EXPECTED, "{env:?}:\n{text}");
        assert_eq!(loops(&text, "compiled=true"), 0, "{env:?}:\n{text}");
        assert_eq!(loops(&text, "compiled=false"), 10, "{env:?}:\n{text}");
    }
}

/// An explicitly static variable with an initializer is one cell; an
/// implicitly static one with an initializer stays on the interpreter.
#[test]
fn only_a_static_cell_is_held() {
    for env in MODES {
        let text = run(STATICS, "statics", env);
        assert_eq!(t_lines(&text), STATICS_EXPECTED, "{env:?}:\n{text}");
        assert_eq!(loops(&text, "compiled=true"), 2, "{env:?}:\n{text}");
        assert_eq!(loops(&text, "reason=ident_lookup"), 1, "{env:?}:\n{text}");
    }
}

/// A called function reaches the variable it names: the block's by its path,
/// the module's by a name the block hides, or its own. A loop that ends
/// early keeps the value it reached. In each instance the loops that call
/// `ma`, `rm` and `lo` compile with the variables held in registers; the
/// others stay on the interpreter.
#[test]
fn a_call_from_a_loop_reaches_the_variable_it_names() {
    for env in MODES {
        let text = run(CALLS, "calls", env);
        assert_eq!(t_lines(&text), CALLS_EXPECTED, "{env:?}:\n{text}");
        assert_eq!(loops(&text, "compiled=true"), 6, "{env:?}:\n{text}");
    }
}

/// `n` instances, each with a process loop over its named block's static
/// variables.
fn instances(n: usize) -> String {
    format!(
        r#"
module sub;
  int o;
  initial begin : b
    int a, c, s;
    a = 1; c = 2; s = 0;
    for (int k = 0; k < 3; k++) s = s + a + c + k;
    o = s;
  end
endmodule
module top;
  for (genvar g = 0; g < {n}; g++) begin : gg
    sub u ();
  end
  initial #1 $display("SCALE %0d %0d", gg[0].u.o, gg[{last}].u.o);
endmodule
"#,
        last = n - 1
    )
}

/// The `SCALE` line of `n` instances and the names their loops asked about.
fn scale(n: usize) -> (String, u64) {
    let sim = xezim::simulate(&instances(n), 10).expect("simulate the instance design");
    let line = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .find(|m| m.starts_with("SCALE"))
        .unwrap_or_else(|| panic!("no SCALE line in {:?}", sim.output));
    (line, sim.process_loop_cell_lookups())
}

/// Four times the instances ask about four times the names. Before, each
/// loop's compile copied the name and type of every block variable of every
/// instance, so four times the instances did sixteen times the work: with
/// 4,000 instances, 48 to 53 s of start-up against 0.6 to 0.8 s before the
/// loops compiled.
#[test]
fn loop_compile_work_grows_with_instances() {
    let (small_line, small) = scale(64);
    let (large_line, large) = scale(256);
    assert_eq!(small_line, "SCALE 12 12");
    assert_eq!(large_line, "SCALE 12 12");
    assert!(small > 0, "no loop asked about a block variable");
    assert!(
        large <= small * 6,
        "names asked about: {small} for 64 instances, {large} for 256"
    );
}
