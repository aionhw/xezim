//! §16.9.3, §16.7, §23.8: a compiled operand or `$past` gate of a
//! sampled-value function reads the variable that its names mean in the
//! assertion's scope, as a compiled boolean does (`sva_leaf_names`):
//! `$past(cb.d)` of a clocking block's input (§14.4), a gate or an
//! operand behind a virtual interface (§25.9), an enum method without
//! parentheses (§6.19.5) and a class's static property (§8.9) stay with the
//! interpreter. The module has a variable with the last part's name, which
//! is quiet for the first ticks, the ones checked against the interpreter,
//! and differs from what the name means after them.

use super::sampled_operand_code::{
    MODES, assert_evals_add_up, assert_no_divergence, counter_of, design_dir, refused_of, run_in,
    t_lines,
};

/// Each assertion compares a sampled-value function of such a name with the
/// same function of a register or a net that keeps what the name must read,
/// so it passes at every tick; `c` counts the passes and the failures.
const NAMES: &str = r#"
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
module sub(input logic clk, input int n, input logic ck2, input logic [3:0] d, bus p);
  logic [3:0] r, rp;
  int c [4][2];
  clocking cb @(posedge ck2); input #1step d; endclocking
  clocking u @(posedge ck2); input #1step d; endclocking
  always @(posedge ck2) begin r <= d; rp <= p.d; end
  a0: assert property (@(posedge clk) n < 2 || $past(cb.d) === $past(r)) c[0][0]++; else c[0][1]++;
  a1: assert property (@(posedge clk) n < 2 || $past(p.cb.d) === $past(rp)) c[1][0]++; else c[1][1]++;
  a2: assert property (@(posedge clk) n < 2 || $rose(p.cb.d[0]) === $rose(rp[0])) c[2][0]++; else c[2][1]++;
  a3: assert property (@(posedge clk) n < 2 || $past(u.d) === $past(r)) c[3][0]++; else c[3][1]++;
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
  sub u(.clk(clk), .n(n), .ck2(ck2), .d(d ^ 4'd3), .p(b2));

  clocking cb @(posedge ck2); input #1step d, s; inout io; endclocking
  clocking cr @(posedge ck2); input #1step e = d; endclocking
  clocking cn @(negedge clk); input #1step d; endclocking
  default clocking dc @(posedge clk); endclocking
  for (genvar g = 0; g < 2; g++) begin : gb
    clocking cb @(posedge ck2); input #1step d; endclocking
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
  wire [3:0] bound = sel ? b2.sig : b.sig;

  property same(p1, p2); @(posedge clk) n < 2 || p1 === p2; endproperty

  `define T(k, e) t``k: assert property (@(posedge clk) n < 2 || (e)) c[k][0]++; else c[k][1]++;
  // The last sample of a clocking block's input (§14.4).
  `T(0, $past(cb.d) === $past(r2))
  `T(1, $past(cb.d, 2) === $past(r2, 2))
  `T(2, $rose(cb.d[0]) === $rose(r2[0]))
  `T(3, $fell(cb.d[1]) === $fell(r2[1]))
  `T(4, $stable(cb.d[2:1]) === $stable(r2[2:1]))
  `T(5, $changed(cb.s.hi) === $changed(rs.hi))
  `T(6, $past(cr.e) === $past(r2))
  `T(7, $past(cn.d[i]) === $past(rn[i]))
  `T(8, $past(top.cb.d) === $past(r2))
  `T(9, $past(u.cb.d) === $past(u.r))
  `T(10, $past(b.cb.d) === $past(rb))
  `T(11, $past(gb[1].cb.d) === $past(r2))
  `T(12, $past(cb.d, 1, , @(posedge ck2)) === $past(r2, 1, , @(posedge ck2)))
  t13: assert property (same($past(cb.d), $past(r2))) c[13][0]++; else c[13][1]++;
  // The gate of $past (§16.9.3).
  `T(14, $past(x, 1, cb.d[0]) === $past(x, 1, r2[0]))
  `T(15, $past(x, 1, v.sig[0]) === $past(x, 1, b.sig[0]))
  // An enum method written without parentheses (§6.19.5) and a static
  // property of a class (§8.9), which stay the same.
  `T(16, $past(st.next) === B)
  `T(17, $past(stat_c::lo) === 4'd5)
  // A signal of the interface instance a virtual interface refers to at the
  // tick, and the block's sample (§25.9).
  `T(18, $past(v.sig) === $past(b.sig))
  `T(19, $past(w.sig) === $past(bound))
  `T(20, $past(y.sig) === $past(bound))
  `T(21, $past(z.sig) === $past(bound))
  `T(22, $past(va[1].sig) === $past(bound))
  `T(23, $past(v.cb.d) === $past(rb))
  `T(24, $rose(w.sig[0]) === $rose(bound[0]))

  initial begin
    #3990;
    for (int k = 0; k < 25; k++) $display("T %0d pass %0d fail %0d", k, c[k][0], c[k][1]);
    for (int k = 0; k < 4; k++) $display("T u%0d pass %0d fail %0d", k, u.c[k][0], u.c[k][1]);
    $finish;
  end
endmodule
"#;

/// `$past` of operands whose text does not give their width and sign: a
/// member of a structure that a clocking block samples, in a concatenation,
/// an input of the block with a name of its own, and the size of a queue.
/// Each of the first six rows of either scope compares a boolean that needs
/// every bit, or the sign, with the same one over a variable of the module
/// (§16.9.3); the last has registers only. All are quiet for eight ticks.
const TYPES: &str = r#"
`timescale 1ps/1ps
package pk;
  typedef struct packed { logic [2:0] hi; logic [4:0] lo; } st_t;
endpackage

module sub(input logic clk, input int n, input logic signed [3:0] y, input pk::st_t s,
           input logic [3:0] x);
  int c [7][2];
  logic signed [3:0] ry = 0;
  pk::st_t rs = 0;
  clocking cb @(posedge clk); input #1step e = y; input #1step s; endclocking
  always @(posedge clk) begin ry <= y; rs <= s; end
  `define T(k, a, b) t``k: assert property (@(posedge clk) n < 4 || (a) === (b)) c[k][0]++; else c[k][1]++;
  // The queue has `size` elements at each tick.
  `define QUEUE \
    int q [$] = '{1, 2, 3, 4, 5, 6}; \
    int size = 6; \
    always @(negedge clk) if (n > 8) begin \
      if (x[1]) begin q.push_back(n); size <= size + 1; end \
      else if (size > 0) begin void'(q.pop_front()); size <= size - 1; end \
    end
  `define ROWS \
    `T(0, !($past({cb.s.hi, 1'b1}) ^ 1'b1), !($past({rs.hi, 1'b1}) ^ 1'b1)) \
    `T(1, !(x[1:0] ^ $past(cb.e)), !(x[1:0] ^ $past(ry))) \
    `T(2, !(x[1:0] ^ $past(cb.e, 2)), !(x[1:0] ^ $past(ry, 2))) \
    `T(3, $past(cb.e) < $signed(x), $past(ry) < $signed(x)) \
    `T(4, $past(cb.e) < 0, $past(ry) < 0) \
    `T(5, $past(q.size()) - 5 < 0, $past(size) - 5 < 0) \
    `T(6, $past(ry) < $past({rs.hi, 1'b1}), $past(ry) < $past({rs.hi, 1'b1}))
  `QUEUE
  `ROWS
endmodule

module top;
  logic clk = 0;
  initial begin #35; forever #5 clk = ~clk; end
  int n = 0, c [7][2];
  logic [31:0] r = 32'h2468ace;
  logic signed [3:0] y = 0, ry = 0;
  logic [3:0] x = 1;
  pk::st_t s = 0, rs = 0;
  clocking cb @(posedge clk); input #1step e = y; input #1step s; endclocking
  always @(negedge clk) if (n > 8) begin
    repeat (3) r = {r[30:0], r[31] ^ r[21] ^ r[1] ^ r[0]};
    s <= r[7:0]; y <= r[21:18]; x <= r[25:22];
  end
  always @(posedge clk) begin n++; ry <= y; rs <= s; end
  sub u(clk, n, y, s, x);
  `QUEUE
  `ROWS
  initial begin
    #2000;
    for (int k = 0; k < 7; k++) $display("T %0d pass %0d fail %0d", k, c[k][0], c[k][1]);
    for (int k = 0; k < 7; k++) $display("T u%0d pass %0d fail %0d", k, u.c[k][0], u.c[k][1]);
    $finish;
  end
endmodule
"#;

/// The reasons and the numbers of the `kind` that stay with the interpreter.
fn left(text: &str, kind: &str) -> Vec<(String, u64)> {
    let reasons = refused_of(text, kind).into_iter();
    reasons.map(|(why, n, _)| (why, n)).collect()
}

/// Each function gives what it means at each of the 395 ticks. When the
/// names were compiled, 19 of the 29 rows read the module's variable.
#[test]
fn names_that_are_no_path_go_to_the_interpreter() {
    let dir = design_dir("operand_names", NAMES);
    let names = (0..25).map(|k| k.to_string());
    let names = names.chain((0..4).map(|k| format!("u{k}")));
    let mut want: Vec<String> = names.map(|r| format!("T {r} pass 395 fail 0")).collect();
    want.sort();
    // The other 30 of the 60 operands and gates are paths of variables.
    // `no_site`: a function with a clocking argument.
    let reasons = [
        ("clocking_variable", 16),
        ("no_site", 2),
        ("other_name", 8),
        ("rooted_name", 2),
        ("select_range", 2),
    ];
    let reasons = reasons.map(|(why, n)| (why.to_string(), n));
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), want, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            let compiled = counter_of(&text, "sampled_operand", "compiled=");
            assert_eq!(compiled, 30, "{env:?}:\n{text}");
            assert_eq!(left(&text, "sampled_operand"), reasons, "{env:?}:\n{text}");
            // Row 22 at its first tick: the default is from before `va` was bound.
            let typed = [("sampled_type".to_string(), 0)];
            assert_eq!(left(&text, "sva_leaf"), typed, "{env:?}:\n{text}");
            let interpreted = counter_of(&text, "sva_leaf", "evals_interpreted=");
            assert_eq!(interpreted, 1, "{env:?}:\n{text}");
            assert_evals_add_up(&text, &format!("{env:?}"));
        }
    }
    let interpreted = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&interpreted), want, "{interpreted}");
}

/// Each row holds at each of the 196 ticks. Before, the program lost the upper
/// bits or the sign of the value. The interpreter evaluates the 12 booleans
/// with such a value at every tick, two of them because their operand calls a
/// method, and never the other two.
#[test]
fn a_past_has_the_width_and_the_sign_of_its_sample() {
    const TICKS: u64 = 196;
    let dir = design_dir("operand_types", TYPES);
    let names = (0..7).map(|k| k.to_string());
    let names = names.chain((0..7).map(|k| format!("u{k}")));
    let want: Vec<String> = names
        .map(|r| format!("T {r} pass {TICKS} fail 0"))
        .collect();
    for env in MODES {
        for verify in [false, true] {
            let mut env = env.to_vec();
            if verify {
                env.push(("XEZIM_PURE_VERIFY", "1"));
            }
            let text = run_in(&dir, &env, &[]);
            assert_eq!(t_lines(&text), want, "{env:?}:\n{text}");
            assert_no_divergence(&text, &format!("{env:?}"));
            let leaf = |key| counter_of(&text, "sva_leaf", key);
            assert_eq!(leaf("compiled="), 12, "{env:?}:\n{text}");
            let reasons = [("sampled_type", 0), ("sampled_value", 2)];
            let reasons = reasons.map(|(why, n)| (why.to_string(), n));
            assert_eq!(left(&text, "sva_leaf"), reasons, "{env:?}:\n{text}");
            let evals = [leaf("evals_interpreted="), leaf("evals_compiled=")];
            assert_eq!(evals, [12 * TICKS, 2 * TICKS], "{env:?}:\n{text}");
            assert_evals_add_up(&text, &format!("{env:?}"));
        }
    }
    let interpreted = run_in(&dir, &[("XEZIM_PURE_EXPRS", "0")], &[]);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&interpreted), want, "{interpreted}");
}
