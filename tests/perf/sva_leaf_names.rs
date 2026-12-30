//! §16.7, §23.8: a compiled boolean of a concurrent assertion reads the
//! variable that its names mean in the assertion's scope. The search for a
//! name of several parts drops the first ones it does not find, so where the
//! module has a variable `d` of its own, `cb.d` of a clocking block (§14.4),
//! `S::d` of a class (§8.9), `vif.d` of a virtual interface (§25.9) and an
//! enum method without parentheses (`st.next`, §6.19.5) came out as `d`.
//! The interpreter evaluates such a boolean. In each design
//! the variable is quiet for the first ticks, which are the ones that are
//! checked against the interpreter, and differs from what the name means
//! after them. The names that are the path of a variable stay compiled.

use super::sva_leaf_code::{
    MODES, assert_evals_add_up, assert_no_divergence, counter, design_dir, refused, run_in, t_lines,
};

/// The samples of a block of the module and of
/// one in an interface instance.
const TWO_BLOCKS: &str = r#"
interface bus_if (input logic ck2);
  logic [3:0] d = 5;
  clocking cb @(posedge ck2); input #1step d; endclocking
endinterface
module top;
  logic clk = 0, ck2 = 0;
  logic [3:0] d = 5, r = 5;
  int n = 0, bad_own = 0, bad_if = 0;
  bus_if b (ck2);
  clocking cb @(posedge ck2); input #1step d; endclocking
  always #5 clk = ~clk;
  initial begin #2; forever #7 ck2 = ~ck2; end
  always @(posedge ck2) r <= d;  // what both blocks sampled last
  // Both signals are quiet for the first ticks and always equal.
  always @(posedge clk) begin
    n <= n + 1;
    if (n > 10) begin d <= d + 3; b.d <= d + 3; end
  end
  assert property (@(posedge clk) n < 10 || cb.d[0] === r[0]) else bad_own++;
  assert property (@(posedge clk) n < 10 || b.cb.d[0] === r[0]) else bad_if++;
  initial begin
    #1000;
    $display("T own block %0d, interface's block %0d", bad_own, bad_if);
    $finish;
  end
endmodule
"#;

const NAMES: &str = r#"
// Names of two or more parts that mean something else than the variable of
// the module that has their last part's name (`d`, `s`, `sig`, `next`, ...).
// Every signal is quiet for the first ticks, so that variable has the right
// value until then. Each assertion compares a name with a register that keeps
// what the name must read, so it passes at every tick; c counts the passes
// and the failures.
`timescale 1ps/1ps
package pk;
  typedef enum logic [1:0] {A, B, C, D} en_t;
  typedef struct packed { logic [1:0] hi; logic [1:0] lo; } pair_t;
endpackage

interface bus(input logic ck);
  logic [3:0] d = 5, sig = 5;
  clocking cb @(posedge ck); input #1step d; endclocking
endinterface

// Blocks in an instance, one of them with the instance's own name, and the
// block of an interface port.
module sub(input logic clk, input logic ck2, input logic [3:0] d, bus p);
  logic [3:0] r, rp;
  int c [4][2];
  clocking cb @(posedge ck2); input #1step d; endclocking
  clocking u @(posedge ck2); input #1step d; endclocking
  always @(posedge ck2) begin r <= d; rp <= p.d; end
  a0: assert property (@(posedge clk) cb.d[0] === r[0]) c[0][0]++; else c[0][1]++;
  a1: assert property (@(posedge clk) p.cb.d[0] === rp[0]) c[1][0]++; else c[1][1]++;
  a2: assert property (@(posedge clk) p.cb.d[2:1] === rp[2:1]) c[2][0]++; else c[2][1]++;
  a3: assert property (@(posedge clk) u.d[0] === r[0]) c[3][0]++; else c[3][1]++;
endmodule

module top;
  import pk::*;
  logic clk = 0, ck2 = 0;
  initial begin #35; forever #5 clk = ~clk; end
  initial begin #2; forever #7 ck2 = ~ck2; end
  int n = 0, c [32][2];
  logic [31:0] x = 32'h2468ace;
  logic [3:0] d = 5, e = 5, sig = 5, lo = 1;
  logic [3:0] io_v = 5;
  wire [3:0] io = io_v;
  en_t next = B, st = A;
  pair_t s = 5, rs;
  logic [3:0] r2, rn, rio, rb;
  logic [1:0] i = 0;
  logic sel = 0;
  bus b(ck2), b2(ck2);
  // `v` is bound by an assignment, `w`, `y` and `z` where they are declared
  // and, at the 100th tick, to the other instance: `w` and `va[1]` in the
  // module, `y` by a class's method, `z` by a task.
  virtual bus v;
  virtual bus w = b, y = b, z = b;
  virtual bus va [2];
  initial begin v = b; va[0] = b2; va[1] = b; end
  class stat_c; static logic [3:0] lo = 5; endclass
  class binder; function void bind_y(); y = b2; endfunction endclass
  binder bnd = new;
  task bind_z(virtual bus to); z = to; endtask
  sub u(.clk(clk), .ck2(ck2), .d(d ^ 4'd3), .p(b2));

  clocking cb @(posedge ck2); input #1step d, s; inout io; endclocking
  clocking cr @(posedge ck2); input #1step e = d; endclocking
  clocking cn @(negedge clk); input #1step d; endclocking
  default clocking dc @(posedge clk); endclocking
  for (genvar g = 0; g < 2; g++) begin : gb
    clocking cb @(posedge ck2); input #1step d; endclocking
    a: assert property (@(posedge clk) cb.d[0] === r2[0]) c[27+g][0]++; else c[27+g][1]++;
  end

  always @(posedge ck2) begin r2 <= d; rs <= s; rio <= io; rb <= b.d; end
  // What a virtual interface leads to changes between the ticks.
  always @(negedge clk) begin
    rn <= d;
    if (n > 8) begin sig <= x[5:2]; b.sig <= x[9:6]; b2.sig <= x[8:5]; end
    if (n == 100) begin w = b2; va[1] = b2; bnd.bind_y(); bind_z(b2); sel <= 1; end
  end
  always @(posedge clk) begin
    n++;
    repeat (3) x = {x[30:0], x[31] ^ x[21] ^ x[1] ^ x[0]};
    i <= x[1:0];
    if (n > 8) begin
      d <= x[5:2]; s <= x[9:6]; e <= x[9:6]; lo <= x[9:6];
      next <= en_t'(x[3:2]); io_v <= x[7:4];
      b.d <= x[8:5]; b2.d <= x[9:6];
    end
  end
  wire [1:0] bound = sel ? b2.sig[1:0] : b.sig[1:0];

  function automatic logic [3:0] f(input logic [3:0] y); return y; endfunction
  function automatic logic g(input logic [3:0] y); return y[0] ^ cb.d[0]; endfunction
  property same(p1, p2); @(posedge clk) p1 === p2; endproperty

  `define T(k, e) t``k: assert property (@(posedge clk) e) c[k][0]++; else c[k][1]++;
  // The last sample of a clocking block's input (§14.4).
  `T(0, cb.d[0] === r2[0])
  `T(1, cb.d[2:1] === r2[2:1])
  `T(2, cb.d[i] === r2[i])
  `T(3, cb.d[i[0] +: 2] === r2[i[0] +: 2])
  `T(4, {2{cb.d}} === {2{r2}})
  `T(5, cb.s.hi[1] === rs.hi[1])
  `T(6, cr.e[0] === r2[0])
  `T(7, cn.d[1:0] + 3'd1 === rn[1:0] + 3'd1)
  `T(8, cb.io[0] === rio[0])
  `T(9, top.cb.d[0] === r2[0])
  `T(10, u.cb.d[0] === u.r[0])
  `T(11, b.cb.d[0] === rb[0])
  `T(12, gb[1].cb.d[0] === r2[0])
  `T(13, f(cb.d) === r2)
  `T(14, g(d) === (d[0] ^ r2[0]))
  t15: assert property (same(cb.d[0], r2[0])) c[15][0]++; else c[15][1]++;
  t16: assert property (cn.d[0] === rn[0]) c[16][0]++; else c[16][1]++;
  `T(17, $isunknown(cb.d[0]) || cb.d[0] === r2[0])
  `T(18, ##1 cb.d[0] === r2[0])
  `T(19, disable iff (cb.d[1] !== r2[1]) cb.d[0] === r2[0])
  // A static property of a class (§8.9), which stays 5.
  `T(29, stat_c::lo[1:0] === 2'b01)
  // An enum method written without parentheses (§6.19.5).
  `T(20, {2{st.next}} === {2{B}})
  // A signal of the interface instance a virtual interface refers to at the
  // tick, and the block's sample (§25.9).
  `T(21, v.sig[1:0] === b.sig[1:0])
  `T(22, w.sig[1:0] === bound)
  `T(23, y.sig[1:0] === bound)
  `T(24, z.sig[1:0] === bound)
  `T(25, va[1].sig[1:0] === bound)
  `T(26, v.cb.d[0] === rb[0])

  initial begin
    #3990;
    for (int k = 0; k < 30; k++) $display("T %0d pass %0d fail %0d", k, c[k][0], c[k][1]);
    for (int k = 0; k < 4; k++) $display("T u%0d pass %0d fail %0d", k, u.c[k][0], u.c[k][1]);
    $finish;
  end
endmodule
"#;

const KEPT: &str = r#"
// Names of two or more parts that are the path of a variable. Each stays
// compiled although the module has a variable named like their last part.
`timescale 1ps/1ps
package pk;
  typedef struct packed { logic [1:0] hi; logic [1:0] lo; } pair_t;
  typedef struct { logic [3:0] fld; } us_t;
  logic [3:0] v = 0;
endpackage
interface bus; logic [3:0] v = 1; modport mp(input v); endinterface
module leaf(input logic clk);
  logic [3:0] v = 2;
  int p = 0, f = 0;
  always @(posedge clk) v <= v + 1;
  a0: assert property (@(posedge clk) top.v[1:0] != 2'd3) p++; else f++;
endmodule
module mid(input logic clk, bus p, bus.mp m);
  leaf l(clk);
  int c [7][2];
  pk::pair_t s = 0;
  always @(posedge clk) s <= s + 1;
  if (1) begin : gm
    logic [3:0] v = 1;
    pk::pair_t s = 1;
    always @(posedge clk) begin v <= v + 1; s <= s + 1; end
    if (1) begin : in
      a0: assert property (@(posedge clk) gm.v[1:0] != 2'd3) c[4][0]++; else c[4][1]++;
      a1: assert property (@(posedge clk) gm.s.lo[1:0] != 2'd3) c[5][0]++; else c[5][1]++;
    end
  end
  a0: assert property (@(posedge clk) l.v[1:0] != 2'd3) c[0][0]++; else c[0][1]++;
  a1: assert property (@(posedge clk) p.v[1:0] != 2'd3) c[1][0]++; else c[1][1]++;
  a2: assert property (@(posedge clk) m.v[1:0] != 2'd3) c[2][0]++; else c[2][1]++;
  a3: assert property (@(posedge clk) s.lo[1:0] != 2'd3) c[3][0]++; else c[3][1]++;
  a6: assert property (@(posedge clk) m0.l.v[1:0] != 2'd3) c[6][0]++; else c[6][1]++;
endmodule
module top;
  logic clk = 0;
  initial forever #5 clk = ~clk;
  int c [12][2];
  logic [3:0] v = 3, lo = 3, fld = 3, \a.v = 4;
  pk::pair_t s = 0; pk::us_t us;
  bus b(); bus bb();
  leaf u(clk); leaf ua [2] (clk);
  mid m0(clk, b, b.mp);
  for (genvar g = 0; g < 2; g++) begin : gb
    logic [3:0] v = g;
    always @(posedge clk) v <= v + 1;
    if (1) begin : in
      a_g: assert property (@(posedge clk) gb[g].v[1:0] != 2'd3) c[8+g][0]++; else c[8+g][1]++;
    end
  end
  always @(posedge clk) begin
    v <= v + 3; lo <= lo + 3; fld <= fld + 3; \a.v <= \a.v + 1; s <= s + 1; us.fld <= us.fld === 4'bx ? 0 : us.fld + 1;
    pk::v <= pk::v + 1; b.v <= b.v + 1; bb.v <= bb.v + 1;
  end
  `define T(k, e) t``k: assert property (@(posedge clk) e) c[k][0]++; else c[k][1]++;
  `T(0, u.v[1:0] != 2'd3)
  `T(1, m0.l.v[1:0] != 2'd3)
  `T(2, s.lo[1:0] != 2'd3)
  `T(3, us.fld[1:0] != 2'd3)
  `T(4, pk::v[1:0] != 2'd3)
  `T(5, bb.v[1:0] != 2'd3)
  `T(6, \a.v [1:0] != 2'd3)
  `T(7, top.u.v[1:0] != 2'd3)
  `T(10, gb[1].v[1:0] != 2'd3)
  `T(11, ua[1].v[1:0] != 2'd3)
  initial begin
    #398;
    for (int k = 0; k < 12; k++) $display("T %0d pass %0d fail %0d", k, c[k][0], c[k][1]);
    for (int k = 0; k < 7; k++) $display("T m%0d pass %0d fail %0d", k, m0.c[k][0], m0.c[k][1]);
    $display("T l pass %0d fail %0d", m0.l.p, m0.l.f);
    $finish;
  end
endmodule
"#;

/// A property of an object isn't allowed in a concurrent assertion (§16.6).
/// xezim accepts one, and this only pins what it reads: the object's
/// property, not the module's variable of that name.
const HANDLE: &str = r#"
class inner_c; logic [3:0] prop = 5; endclass
class holder; logic [3:0] prop = 5; inner_c inner = new; endclass
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [3:0] prop = 5;
  int n = 0, bad = 0;
  holder h = new;
  always @(posedge clk) begin n <= n + 1; if (n > 8) prop <= n[3:0]; end
  a0: assert property (@(posedge clk) h.prop[1:0] === 2'b01) else bad++;
  a1: assert property (@(posedge clk) h.inner.prop[1:0] === 2'b01) else bad++;
  initial begin #400 $display("T bad %0d", bad); $finish; end
endmodule
"#;

/// Run `design` in every mode, with the first evaluations or every
/// evaluation checked, and with nothing compiled: the `T` lines are `want`,
/// `compiled` booleans have a program and `left`, by reason, have none.
fn check(tag: &str, design: &str, want: &[String], compiled: u64, left: &[(&str, u64)]) {
    let dir = design_dir(tag, design);
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), want, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            assert_eq!(counter(&text, "compiled="), compiled, "{env:?}:\n{text}");
            let reasons = refused(&text);
            let reasons: Vec<(&str, u64)> =
                reasons.iter().map(|(w, n, _)| (w.as_str(), *n)).collect();
            assert_eq!(reasons, left, "{env:?}:\n{text}");
            assert_evals_add_up(&text, &format!("{env:?}"));
        }
    }
    let interpreted = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&interpreted), want, "{interpreted}");
}

/// The `T` lines of the rows `rows`, each with `pass` passes and `fail`
/// failures.
fn rows(rows: impl IntoIterator<Item = String>, pass: u32, fail: u32) -> Vec<String> {
    rows.into_iter()
        .map(|r| format!("T {r} pass {pass} fail {fail}"))
        .collect()
}

/// The example of the issue: before, each assertion failed 38 times.
#[test]
fn a_clocking_blocks_input_is_its_last_sample() {
    let want = ["T own block 0, interface's block 0".to_string()];
    check(
        "two_blocks",
        TWO_BLOCKS,
        &want,
        0,
        &[("clocking_variable", 2)],
    );
}

/// Each name reads what it means at each of the 395 ticks (394 behind
/// `##1`), whatever the block, the scope, the select and the place in the
/// boolean. Before, 22 of the 34 rows read the module's variable. The six
/// booleans that count under another reason weren't compiled before either.
#[test]
fn names_that_are_no_path_go_to_the_interpreter() {
    let mut want = rows((0..30).map(|k| k.to_string()), 395, 0);
    want[18] = "T 18 pass 394 fail 0".to_string();
    want.extend(rows((0..4).map(|k| format!("u{k}")), 395, 0));
    let left = [
        ("clocking_variable", 22),
        ("not_a_variable", 4),
        ("other_name", 2),
        ("rooted_name", 2),
        ("select_range", 2),
        ("shape", 2),
    ];
    check("names", NAMES, &want, 0, &left);
}

/// The paths of variables stay compiled: an instance's, an instance array
/// element's, a generate block's, a member's, a package's, one from the top
/// and an escaped name with a dot. The three that go through a port or name
/// the instance around them are rooted names, as before. Each row looks at a
/// counter that is 3 modulo 4 at 10 of the 40 ticks.
#[test]
fn the_paths_of_variables_stay_compiled() {
    let names = (0..12).map(|k| k.to_string());
    let names = names.chain((0..7).map(|k| format!("m{k}")));
    let want = rows(names.chain(["l".to_string()]), 30, 10);
    check("kept", KEPT, &want, 20, &[("rooted_name", 3)]);
}

/// See `HANDLE`.
#[test]
fn an_objects_property_is_read_from_the_object() {
    let want = ["T bad 0".to_string()];
    check("handle", HANDLE, &want, 0, &[("other_name", 2)]);
}
