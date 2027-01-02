//! §6.21, §7.2, §13.5: process blocks whose locals carry reals, are set
//! through void-function outputs, or are unpacked structs, run compiled
//! and print what the interpreter prints.
//!
//! Each `always` block declares its working values inside it: a static real
//! read before it is written (it keeps its value between wakes, and each
//! instance of a module keeps its own), a real set only inside a loop that
//! may not run, reals written through the outputs of a void function in a
//! branch, an output actual that is also an input (it carries), static and
//! automatic unpacked-struct locals assigned from a struct-returning call,
//! from an assignment pattern and from another struct, read by member,
//! passed whole to an input formal and copied whole to a module variable, a
//! struct of an int, a bit and a real, a struct member read before it is
//! written (the struct carries), and an int written on one path only (the
//! other path reads its default, 0). The expected lines are the
//! interpreter's: the build before this change ran every one of these
//! blocks interpreted. Only the block whose struct member carries may still
//! leave the compiled path.

use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ns
package p;
  typedef struct { real V; real I; real R; } ee_t;
  typedef struct { int n; bit f; real x; } mix_t;
  function automatic ee_t mk(input real a, input real b);
    ee_t e;
    e.V = a; e.I = b; e.R = a + b;
    return e;
  endfunction
  function automatic mix_t mkmix(input int k);
    return '{n: k * 3, f: k[0], x: k * 0.25};
  endfunction
  function automatic real sum3(input ee_t e); return e.V + 2.0 * e.I + 3.0 * e.R; endfunction
  function automatic void split(input real a, output real lo, output real hi);
    lo = a * 0.5; hi = a * 2.0;
  endfunction
  function automatic void twice(input real a, output real b); b = a + a; endfunction
endpackage

module acc_cell(input int tick, output real acc);
  import p::*;
  initial acc = 0.0;
  always @(tick) begin : work
    real carry;              // read before written: keeps its value between wakes
    if (tick > 1) acc = acc + carry;
    carry = tick * 1.5;
  end
endmodule

module top;
  import p::*;
  int tick = 0;
  real a_carry, a_loop, a_out, a_inout, a_sc, a_sa, a_mix, a_pc, a_def;
  real u1_acc, u2_acc;
  ee_t g = '{V: 1.0, I: 2.0, R: 3.0};
  ee_t h;
  initial begin a_carry = 0; a_loop = 0; a_out = 0; a_inout = 0; a_sc = 0; a_sa = 0; a_mix = 0; a_pc = 0; a_def = 0; end

  acc_cell u1(.tick(tick), .acc(u1_acc));
  acc_cell u2(.tick(tick * 2), .acc(u2_acc));

  always #1 tick++;

  // §6.21: a static real read before it is written carries between wakes.
  always @(tick) begin : carried_real
    real prev;
    a_carry = a_carry + prev;
    prev = tick * 0.5;
  end

  // A value set only inside a loop that may not run keeps the last one.
  always @(tick) begin : loop_set
    real t;
    int j;
    j = 0;
    while (j < tick % 3) begin t = tick + j; j++; end
    a_loop = a_loop + t;
  end

  // §13.5: outputs of a void function, in a branch, are written whole.
  always @(tick) begin : out_args
    real lo, hi;
    if (tick % 2 == 0) begin
      split(tick, lo, hi);
      a_out = a_out + lo + hi;
    end
  end

  // An output that is also an input is read first: it carries.
  always @(tick) begin : in_and_out
    real b;
    twice(b + 1.0, b);
    a_inout = b;
  end

  // §7.2: a static struct local from a struct-returning call, read by
  // member, passed whole, copied whole both ways.
  always @(tick) begin : struct_call
    ee_t r;
    r = mk(tick, 0.5);
    a_sc = a_sc + r.V + r.R + sum3(r);
    h = r;
    r = g;
    a_sc = a_sc + r.I;
    r = '{V: 4.0, I: tick, R: 6.0};
    a_sc = a_sc + sum3(r);
  end

  // An automatic struct local.
  always @(tick) begin : struct_auto
    automatic ee_t r;
    r.V = tick; r.I = 1.0; r.R = r.V * 2.0;
    a_sa = a_sa + sum3(r) + h.R;
  end

  // A struct of an int, a bit and a real.
  always @(tick) begin : struct_mix
    mix_t m;
    m = mkmix(tick);
    a_mix = a_mix + m.n + m.f + m.x;
  end

  // A member read before it is written: the struct carries.
  always @(tick) begin : struct_carry
    ee_t r;
    a_pc = a_pc + r.V;
    r = mk(tick, 1.0);
  end

  // An int written on one path only reads its default on the other.
  always @(tick) begin : default_read
    automatic int n;
    if (tick % 3 == 0) n = 7;
    a_def = a_def + n;
  end

  initial begin
    #40.5;
    $display("R|carry %.3f", a_carry);
    $display("R|loop %.3f", a_loop);
    $display("R|out %.3f", a_out);
    $display("R|inout %.3f", a_inout);
    $display("R|sc %.3f", a_sc);
    $display("R|sa %.3f", a_sa);
    $display("R|mix %.3f", a_mix);
    $display("R|pc %.3f", a_pc);
    $display("R|def %.3f", a_def);
    $display("R|h %.3f %.3f %.3f", h.V, h.I, h.R);
    $display("R|cells %.3f %.3f", u1_acc, u2_acc);
    $finish;
  end
endmodule"#;

const EXPECTED: &[&str] = &[
    "R|carry 390.000",
    "R|loop 833.000",
    "R|out 1050.000",
    "R|inout 2199023255550.000",
    "R|sc 7640.000",
    "R|sa 6660.000",
    "R|mix 2685.000",
    "R|pc 780.000",
    "R|def 91.000",
    "R|h 40.000 0.500 40.500",
    "R|cells 1170.000 2340.000",
];

fn run(src: &str, envs: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_process_block_locals_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args([
        "--simulate",
        "-s",
        "top",
        path.to_str().unwrap(),
        "--no-cache",
    ]);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

fn result_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("R|")).collect()
}

#[test]
fn process_block_locals_match_interpreter() {
    let text = run(SRC, &[("XEZIM_FALLBACK_SITES", "1")]);
    assert_eq!(result_lines(&text), EXPECTED, "output:\n{text}");
    assert!(
        !text.contains("reason=static_block_local"),
        "a block with carried static locals left the compiled path:\n{text}"
    );
    let whole = text
        .lines()
        .filter(|l| l.contains("[FALLBACK] stmt-whole"))
        .count();
    assert!(
        whole <= 1,
        "only the block whose struct member carries may run interpreted:\n{text}"
    );
}
