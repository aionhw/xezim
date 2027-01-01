//! §7.2, §13.4.1, §13.5: free functions over unpacked structs print what
//! the interpreter prints when they run compiled.
//!
//! Functions return an unpacked struct from a named, ordered and default
//! assignment pattern, from a struct formal or local returned whole, from
//! a call to another struct-returning function and through the result
//! variable's members; they keep struct locals, mix 2-state and 4-state
//! members (a 4-state member starts at x), and take struct formals as
//! input, output, inout and ref (§13.5.2: copied in and out). A pattern
//! reading its own target, a whole read of the result variable, a nested
//! struct, a struct with an array member and a struct formal handed whole
//! to another call keep the interpreter. The expected lines are the
//! interpreter's (`XEZIM_COMPILE_METHODS=0`); compiled runs
//! (`XEZIM_METHOD_TIER=0` and the default tier) must print them exactly.

use std::process::Command;

const SRC: &str = r#"`timescale 1ns/1ns
package sr;
  typedef struct { real V; real I; real R; } ee_t;
  typedef struct { int n; logic [7:0] b; real x; } mix_t;
  typedef struct { ee_t e; int k; } nest_t;
  typedef struct { int a [0:1]; real r; } arr_t;
  localparam real R_OPEN = 1.0e30;

  function automatic bit is_open(input real r);
    return r >= R_OPEN;
  endfunction
  function automatic real gof(input real r);
    if (is_open(r) || r <= 0.0) return 0.0;
    return 1.0 / r;
  endfunction
  function automatic ee_t drive(input real g, input real j);   // local struct, member writes, whole return
    ee_t s;
    if (g > 0.0) begin s.V = j / g; s.I = 0.0; s.R = 1.0 / g; end
    else begin s.V = 0.0; s.I = j; s.R = R_OPEN; end
    return s;
  endfunction
  function automatic ee_t rest(input ee_t node, input ee_t own);  // named pattern, struct call return
    if (node.R == 0.0)
      return '{V: node.V, I: 0.0, R: 0.0};
    return drive(gof(node.R) - gof(own.R), node.I + node.V * gof(node.R) - own.I);
  endfunction
  function automatic ee_t series(input ee_t d, input real r);    // formal returned whole
    if (is_open(d.R)) return d;
    return '{V: d.V + d.I * d.R, I: 0.0, R: d.R + r};
  endfunction
  function automatic ee_t ordered(input real a);                 // ordered and default patterns
    if (a > 1.0) return '{a, a * 2.0, a * 3.0};
    return '{default: a};
  endfunction
  function automatic ee_t viares(input real v);                  // result variable members
    viares.V = v;
    viares.I = v + 1.0;
    if (v > 2.0) return viares;                                  // a whole read of the result
    viares.R = 7.0;
  endfunction
  function automatic ee_t swapped(input ee_t d);                 // a pattern reading its own target
    ee_t t;
    t = d;
    t = '{V: t.I, I: t.V, R: t.R};
    return t;
  endfunction
  function automatic mix_t mixf(input int n);                    // 4-state and 2-state members
    mix_t m;
    m.n = n * 3;
    if (n > 1) m.b = n;                                          // otherwise stays x
    m.x = n / 2.0;
    return m;
  endfunction
  function automatic nest_t nested(input real v);                // nested struct: interpreter
    nest_t t;
    t.e = drive(1.0, v);
    t.k = 5;
    return t;
  endfunction
  function automatic arr_t witharr(input int n);                 // array member: interpreter
    arr_t t;
    t.a[0] = n; t.a[1] = n + 1; t.r = 0.5;
    return t;
  endfunction
  function automatic ee_t chain(input int depth, input ee_t d);  // recursion with a struct local
    ee_t mine;
    mine = series(d, 1.0);
    if (depth == 0) return mine;
    return chain(depth - 1, mine);
  endfunction
  function automatic void outs(input real x, output ee_t o, inout ee_t io, ref ee_t r);
    o.V = x; o.I = 2.0 * x;                                      // o.R keeps its default
    io.V = io.V + x;
    r.R = r.R * 2.0;
  endfunction
endpackage

module top;
  import sr::*;
  ee_t a, b, c, o, io, rr;
  mix_t m;
  nest_t nt;
  arr_t at;
  real acc;
  real acc_a [0:15];
  initial begin
    a = '{V: 1.0, I: 0.5, R: 2.0};
    b = '{V: 0.0, I: 0.25, R: 4.0};
    io = '{V: 1.0, I: 1.0, R: 1.0};
    rr = '{V: 0.0, I: 0.0, R: 1.0};
    acc = 0.0;
    foreach (acc_a[i]) acc_a[i] = 0.0;
    for (int n = 0; n < 40; n++) begin
      c = rest(a, b);                 acc_a[0] += c.V + c.I + c.R * 1.0e-3;
      c = rest('{V: 2.0, I: 0.0, R: 0.0}, b); acc_a[1] += c.V;
      c = series(c, n);               acc_a[2] += c.V + c.R;
      c = series('{V: 1.0, I: 2.0, R: R_OPEN}, 1.0); acc_a[3] += c.I;
      c = ordered(n * 0.25);          acc_a[4] += c.V + c.I + c.R;
      c = viares(n * 0.125);          acc_a[5] += c.V + c.I + c.R;
      c = swapped(a);                 acc_a[6] += c.V * 10.0 + c.I;
      m = mixf(n % 4);                acc_a[7] += m.n + m.x + (m.b === 8'bx ? 100.0 : m.b);
      nt = nested(n);                 acc_a[8] += nt.e.V + nt.k;
      at = witharr(n);                acc_a[9] += at.a[1] + at.r;
      c = chain(n % 5, a);            acc_a[10] += c.V + c.R;
      outs(n * 1.0, o, io, rr);       acc_a[11] += o.V + o.I + (o.R == 0.0 ? 1.0 : 2.0);
      a.V = a.V + 0.5;
    end
    foreach (acc_a[i]) acc += acc_a[i];
    $display("C|acc %.12g", acc);
    foreach (acc_a[i]) $display("C|part %0d %.12g", i, acc_a[i]);
    $display("C|last %.12g %.12g %.12g", c.V, c.I, c.R);
    $display("C|io %.12g %.12g %.12g rr %.6g", io.V, io.I, io.R, rr.R);
    $display("C|m %0d %b %.3f", m.n, m.b, m.x);
  end
endmodule
"#;

const EXPECTED: &[&str] = &[
    "C|acc 11196.66",
    "C|part 0 900.16",
    "C|part 1 80",
    "C|part 2 860",
    "C|part 3 80",
    "C|part 4 1162.5",
    "C|part 5 354",
    "C|part 6 630",
    "C|part 7 2260",
    "C|part 8 980",
    "C|part 9 840",
    "C|part 10 670",
    "C|part 11 2380",
    "C|part 12 0",
    "C|part 13 0",
    "C|part 14 0",
    "C|part 15 0",
    "C|last 21.5 0 7",
    "C|io 781 1 1 rr 1.09951e+12",
    "C|m 9 00000011 1.500",
];

fn run(src: &str, envs: &[(&str, &str)]) -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_struct_calls_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", path.to_str().unwrap(), "--no-cache"]);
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
    text.lines().filter(|l| l.starts_with("C|")).collect()
}

#[test]
fn struct_functions_match_interpreter() {
    let ast = run(SRC, &[("XEZIM_COMPILE_METHODS", "0")]);
    assert_eq!(result_lines(&ast), EXPECTED, "interpreter:\n{ast}");
    let compiled = run(SRC, &[("XEZIM_METHOD_TIER", "0"), ("XEZIM_FALLBACK_SITES", "1")]);
    assert_eq!(result_lines(&compiled), EXPECTED, "compiled:\n{compiled}");
    let default = run(SRC, &[]);
    assert_eq!(result_lines(&default), EXPECTED, "default:\n{default}");
    for f in ["drive", "rest", "series", "ordered", "mixf", "outs"] {
        assert!(
            compiled.contains(&format!("runs-compiled scope=__free_fn__sr.{f}\n")),
            "`{f}` did not run as a compiled method:\n{compiled}"
        );
    }
    for f in ["swapped", "viares", "nested", "witharr", "chain"] {
        assert!(
            !compiled.contains(&format!("runs-compiled scope=__free_fn__sr.{f}\n")),
            "`{f}` ran compiled:\n{compiled}"
        );
    }
}
