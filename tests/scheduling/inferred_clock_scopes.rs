//! §16.9.3, §16.14.6, §14.12: the clock of a sampled-value call or an
//! assertion that names none. In an always block it is the block's own: the
//! one edge whose signal the body names nowhere else, in a body without a
//! further wait. Only a call without such a clock (in a function, an initial
//! block, an `always_comb`, a block that waits) takes the default clocking,
//! and that is the one of its own scope. One default clocking, the last one
//! set up, was used for the whole design, also by modules without any and
//! before a block's own clock, and a block with a reset in front of the clock
//! (`@(negedge rst_n or posedge clk)`) sampled at the reset.
//!
//! The designs compare each call with a history kept on the clock the rule
//! names. Verilator 5.046 gives the same rows where it follows the same rule. It
//! prefers a default clocking to a block's own clock, samples on both edges of
//! a block with two, and runs an action block before the nonblocking
//! assignments of its tick.

use std::path::{Path, PathBuf};
use std::process::Command;

const RULES: &str = r#"
// The clock of a sampled-value call without a clock argument (§16.9.3, §16.14.6). Each row reads $past(d) in one kind of
// procedure and compares it with a history of d on the clock the rule names: `h_clk`, `h_neg`, `h_both` or `h_slow`. d changes
// between all edges, so the histories differ. A history is written with <=, so a read at an edge still sees the edge before.
`timescale 1ns/10ps
`define SEE(i, H) begin n[i]++; if ($past(d) !== H && $realtime > 100) bad[i]++; end
`define HIST(ev, H) logic [15:0] H = 'x; always ev H <= d;
module rules #(parameter string WHO = "") (input logic clk, slow, rst_n, input logic [15:0] d);
`ifdef DEFAULTS
  default clocking cb @(posedge slow); endclocking
`endif
  `HIST(@(posedge clk), h_clk) `HIST(@(negedge clk), h_neg) `HIST(@(posedge clk or negedge clk), h_both) `HIST(@(posedge slow), h_slow) `HIST(@(negedge rst_n), h_rst)
  int n [24], bad [24]; logic x; int y = 0;
  // One edge: the block's own clock, also beside a default clocking.
  always @(posedge clk) `SEE(0, h_clk)
  always @(negedge clk) `SEE(1, h_neg)
  always_ff @(posedge clk) begin x <= d[0]; `SEE(2, h_clk) end
  // Clock and reset: the edge whose signal the body doesn't name, in either order.
  always @(posedge clk or negedge rst_n) if (!rst_n) y <= 0; else `SEE(3, h_clk)
  always @(negedge rst_n or posedge clk) if (!rst_n) y <= 0; else `SEE(4, h_clk)
  // A name in an assertion statement or in the arguments of a sampled-value call doesn't count.
  always @(negedge rst_n or posedge clk) if (!rst_n) y <= 0; else begin if ($rose(clk)) y <= y + 1; assert (clk || !clk); `SEE(5, h_clk) end
`ifdef DEFAULTS
  // No single edge is left, the body waits, or there's no edge at all: the default clocking.
  always @(posedge clk or negedge rst_n) `SEE(6, h_slow)
  always @(negedge rst_n or posedge clk) begin if ($past(d, 1, rst_n) === 16'd0) y <= 0; `SEE(7, h_slow) end
  always @(posedge clk or negedge rst_n) if (!rst_n || !clk) y <= 0; else `SEE(8, h_slow)
  always @(posedge clk) if (clk) `SEE(9, h_slow)
  always @(posedge clk) begin `SEE(10, h_slow) #0.2 y <= y + 1; end
  always @(posedge clk) begin `SEE(11, h_slow) wait (d[0]) y <= y + 1; end
  function automatic logic [15:0] past_d(); return $past(d); endfunction
  always @(posedge clk) begin n[12]++; if (past_d() !== h_slow && $realtime > 100) bad[12]++; end
  initial forever begin @(posedge clk); #0.2 `SEE(13, h_slow) end
  logic t = 0; logic [15:0] q; always_comb q = t ? $past(d) : $past(d); always #1.7 begin t = ~t; #0.1 n[14]++; if ($realtime > 100 && q !== h_slow) bad[14]++; end
`else
  // As above, without a default clocking: the only edge that the body doesn't name, else the block's first one.
  always @(posedge clk or negedge rst_n) `SEE(6, h_clk)
  always @(negedge rst_n or posedge clk) begin `SEE(7, h_rst) end
  always @(posedge clk) if (clk) `SEE(9, h_clk)
  always @(posedge clk) begin `SEE(10, h_clk) #0.2 y <= y + 1; end
  always @(negedge rst_n or posedge clk) if (!rst_n) y <= 0; else begin `SEE(11, h_clk) #0.2 y <= y + 1; end
  // The body names both edges: the one that its leading reset branch doesn't test.
  always @(negedge rst_n or posedge clk) if (!rst_n) y <= 0; else if (clk) `SEE(12, h_clk)
`endif
  always @(edge clk) `SEE(15, h_both)
  // The other functions, at the ticks of the block's clock.
  logic b, h_b = 'x; assign b = d[3]; always @(posedge clk) h_b <= b;
  always @(posedge clk) begin n[16]++; if ($realtime > 100 && {$rose(b), $fell(b), $stable(b), $changed(b)} !== {b & ~h_b, ~b & h_b, b == h_b, b != h_b}) bad[16]++; end
  final for (int i = 0; i < 24; i++) if (n[i]) $display("T %s row %0d: %0d reads, %0d wrong", WHO, i, n[i], bad[i]);
endmodule
module top;
  logic clk = 0, slow = 0, rst_n = 1; logic [15:0] d = 16'h1111;
  always #5 clk = ~clk; always #17 slow = ~slow; always begin #43 rst_n = 0; #1 rst_n = 1; end always #1 d <= #0.5 d * 16'd4093 + 16'd77;
  rules #("top") u (.*);
  initial #4000 $finish;
endmodule
"#;

const SCOPES: &str = r#"
// Which default clocking counts where (§14.12). Each scope counts what it samples and compares it with its own clock `k`.
`timescale 1ns/10ps
`ifndef EDGE
 `define EDGE posedge
`endif
`define BODY \
  int ticks = 0, passes = 0, n = 0, bad = 0; logic [15:0] h = 'x; \
  always @(`EDGE k) begin if ($realtime > 0) ticks++; h <= d; end \
  assert property (1'b1) if ($realtime > 0) passes++; \
  function automatic logic [15:0] past_d(); return $past(d); endfunction \
  always @(top.rd) begin n++; if (past_d() !== h && $realtime > 100) bad++; end
interface bus (input logic k, input logic [15:0] d);
  default clocking cb @(`EDGE k); endclocking
  `BODY
endinterface
module leaf (input logic k, input logic [15:0] d);
  default clocking @(`EDGE k); endclocking
  `BODY
endmodule
module later (input logic k, input logic [15:0] d);   // named as the default after its declaration, and used in a generate block
  clocking cb @(`EDGE k); endclocking
  default clocking cb;
  if (1) begin : g
    if (1) begin : h2 `BODY end
  end
endmodule
module own_block (input logic k, input logic [15:0] d);   // no default clocking of its own: its block's clock, whatever the others have
  int ticks = 0, n = 0, bad = 0; logic [15:0] h = 'x;
  always @(posedge k) begin h <= d; n++; if ($past(d) !== h && $realtime > 100) bad++; end
endmodule
module swapped (input logic slow, clk, input logic [15:0] d);   // ports named like the nets of the module around it, the other way round
  wire k = clk; default clocking @(`EDGE clk); endclocking
  `BODY
endmodule
module unclocked; int passes = 0; assert property (1'b1) if ($realtime > 0) passes++; endmodule   // not legal (no clock at all): it takes the clock around it, as before
`ifdef NESTED
module outer (input logic k, other, input logic [15:0] d);
  default clocking cb @(`EDGE k); endclocking
  module inner; `BODY endmodule                                                                  // §14.12: the outer default clocking reaches it
  module inner_own; default clocking cb @(`EDGE other); endclocking int ticks = 0, passes = 0; always @(`EDGE other) if ($realtime > 0) ticks++; assert property (1'b1) if ($realtime > 0) passes++; endmodule
  inner i (); inner_own o ();
endmodule
`endif
module top;
  logic clk = 0, slow = 0; logic [15:0] d = 16'h1111;
  always #5 clk = ~clk; always #17 slow = ~slow; always #1 d <= #0.5 d * 16'd4093 + 16'd77; logic rd = 0; always #0.7 rd = ~rd;
  logic [15:0] d2 = 16'h2222; always #1 d2 <= #0.5 d2 * 16'd4093 + 16'd79;
  leaf a (clk, d); leaf b (slow, d); bus f (slow, d); bus g (clk, d);
  leaf r (slow, d2); swapped t (clk, slow, d); swapped u (slow, clk, d2);
  later c (slow, d); later e (clk, d);
  own_block p (clk, d); own_block q (slow, d);
  for (genvar i = 0; i < 2; i++) begin : gen if (i == 0) begin : s leaf l (slow, d); end else begin : s leaf l (clk, d); end end
`ifdef TOP
  // The top module's own default clocking stays out of the instances that have one, and out of blocks with a clock.
  wire k = slow; default clocking tcb @(`EDGE k); endclocking
  `BODY
  unclocked w ();
  sequence two; d[0] ##1 d[1]; endsequence
  logic h0 = 0; int right = 0, seen = 0; always @(two) seen++; always @(`EDGE k) begin if (h0 && d[1]) right++; h0 <= d[0]; end
`endif
`ifdef NESTED
  outer o (slow, clk, d);
`endif
  initial begin #3999
    $display("T leaf fast: %0d of %0d ticks, %0d of %0d wrong", a.passes, a.ticks, a.bad, a.n); $display("T leaf slow: %0d of %0d ticks, %0d of %0d wrong", b.passes, b.ticks, b.bad, b.n);
    $display("T later slow: %0d of %0d ticks, %0d of %0d wrong", c.g.h2.passes, c.g.h2.ticks, c.g.h2.bad, c.g.h2.n); $display("T later fast: %0d of %0d ticks, %0d of %0d wrong", e.g.h2.passes, e.g.h2.ticks, e.g.h2.bad, e.g.h2.n);
    $display("T interface slow: %0d of %0d ticks, %0d of %0d wrong", f.passes, f.ticks, f.bad, f.n); $display("T interface fast: %0d of %0d ticks, %0d of %0d wrong", g.passes, g.ticks, g.bad, g.n);
    $display("T generated slow: %0d of %0d ticks, %0d of %0d wrong", gen[0].s.l.passes, gen[0].s.l.ticks, gen[0].s.l.bad, gen[0].s.l.n); $display("T generated fast: %0d of %0d ticks, %0d of %0d wrong", gen[1].s.l.passes, gen[1].s.l.ticks, gen[1].s.l.bad, gen[1].s.l.n);
    $display("T second operand slow: %0d of %0d ticks, %0d of %0d wrong", r.passes, r.ticks, r.bad, r.n);
    $display("T swapped slow: %0d of %0d ticks, %0d of %0d wrong", t.passes, t.ticks, t.bad, t.n); $display("T swapped fast: %0d of %0d ticks, %0d of %0d wrong", u.passes, u.ticks, u.bad, u.n);
    $display("T block fast: %0d of %0d wrong", p.bad, p.n); $display("T block slow: %0d of %0d wrong", q.bad, q.n);
`ifdef TOP
    $display("T top slow: %0d of %0d ticks, %0d of %0d wrong", passes, ticks, bad, n); $display("T no clock of its own: %0d of %0d ticks", w.passes, ticks);
    $display("T sequence event: %0d of %0d", seen, right);
`endif
`ifdef NESTED
    $display("T nested: %0d of %0d ticks, %0d of %0d wrong", o.i.passes, o.i.ticks, o.i.bad, o.i.n); $display("T nested with its own: %0d of %0d ticks", o.o.passes, o.o.ticks);
`endif
    $finish; end
endmodule
"#;

const FORMS: &str = r##"
// `$past(d)` in the statements and expressions of an always block, each compared with the history on its clock.
`timescale 1ns/10ps
module top;
  logic clk = 0, slow = 0; logic [15:0] d = 16'h1111, h = 16'h1111; int n [32], bad [32]; int x = 0; string s;
  always #5 clk = ~clk; always #17 slow = ~slow; always #1 d <= #0.5 d * 16'd4093 + 16'd77;
  always @(posedge clk) h <= d;
`ifdef DEFAULTS
  default clocking cb @(posedge slow); endclocking
`endif
  function automatic logic same(input logic [15:0] a, b); return a === b; endfunction
  function automatic logic [15:0] id(input logic [15:0] a); return a; endfunction
`define T(i, S, E) logic [31:0] v``i; always @(posedge clk) begin n[i]++; v``i = 'x; S if (v``i !== (E) && $realtime > 40) bad[i]++; end
  `T(0, v0 = $past(d);, h)
  `T(1, if ($past(d) inside {[h:h]}) v1 = 1; else v1 = 0;, 1)
  `T(2, v2 = {2{$past(d)}};, {h, h})
  `T(3, assert ($past(d) === h) v3 = 1; else v3 = 0;, 1)
  `T(4, case ($past(d)) h: v4 = 1; default: v4 = 0; endcase, 1)
  `T(5, case (1'b1) $past(d) === h: v5 = 1; default: v5 = 0; endcase, 1)
  `T(6, v6 = same($past(d), h);, 1)
  `T(7, v7 = 0; for (int i = 0; i < 2 && $past(d) === h; i++) v7++;, 2)
  `T(8, v8 = 0; repeat ($past(d) === h ? 3 : 1) v8++;, 3)
  `T(9, v9 = 0; while (v9 < 4 && $past(d) === h) v9++;, 4)
  `T(10, begin automatic logic [15:0] l = $past(d); v10 = l; end, h)
  `T(11, unique if ($past(d) === h) v11 = 1; else v11 = 0;, 1)
  `T(12, v12 = $past(d) === h ? 1 : 0;, 1)
  `T(13, v13 = 0; for (int i = 0; i < 2; i++) v13 += $past(d);, h + h)
  `T(14, $sformat(s, "%h", $past(d)); v14 = s == $sformatf("%h", h);, 1)
  `T(15, v15 = 16'($past(d)) + 0;, h)
  `T(16, v16[7:0] = $past(d) >> 4; v16[31:8] = 0;, (h >> 4) & 255)
  `T(17, v17 = {<<8{$past(d)}};, {h[7:0], h[15:8], 16'd0})
  `T(18, v18 = id(.a($past(d)));, h)
  `T(19, v19 = 0; do v19++; while (v19 < 4 && $past(d) === h);, 4)
  initial #2000 begin for (int i = 0; i < 20; i++) $display("T %0d: %0d of %0d wrong", i, bad[i], n[i]); $finish; end
endmodule
"##;

const PLACES: &str = r##"
// Default clockings in a program and an interface, and calls in the action blocks of assertions. Each row counts reads or ticks.
`timescale 1ns/10ps
program prg (input logic k);
  default clocking cb @(posedge k); endclocking
  int passes = 0; assert property (1'b1) if ($realtime > 0) passes++;
  initial #5000 ;   // a run ends with its last program
endprogram
interface bus (input logic k, input logic [15:0] d);
  default clocking cb @(negedge k); endclocking
  function automatic logic [15:0] past_d(); return $past(d); endfunction
  int ticks = 0; always @(negedge k) if ($realtime > 0) ticks++;
  int passes = 0; assert property (1'b1) if ($realtime > 0) passes++;
endinterface
module act (input logic clk, slow, input logic [15:0] d);
`ifdef DEFAULTS
  default clocking cb @(posedge slow); endclocking
`endif
  // An action block runs after the tick: `now` is the sample of the tick itself, `last` the one before.
  logic [15:0] now = 'x, last = 'x; always @(posedge clk) begin now <= d; last <= now; end
  int n [3], bad [3];
`define SEEN(i) begin n[i]++; if ($realtime > 100 && $past(d) !== last) bad[i]++; end
  assert property (@(posedge clk) 1'b1) `SEEN(0)
  assert property (@(posedge clk) 1'b0) else `SEEN(1)
  always @(posedge clk) assert property (1'b1) `SEEN(2)
endmodule
module top;
  logic clk = 0, slow = 0; logic [15:0] d = 16'h1111;
  always #5 clk = ~clk; always #17 slow = ~slow; always #1 d <= #0.5 d * 16'd4093 + 16'd77;
  prg p (slow); bus fast (clk, d); bus late (slow, d); act a (.*);
  int slow_ticks = 0; always @(posedge slow) slow_ticks++;
  logic [15:0] h_fast = 'x, h_late = 'x; int n = 0, bad_fast = 0, bad_late = 0;
  always @(negedge clk) h_fast <= d;
  always @(negedge slow) h_late <= d;
  always @(posedge clk) begin n++; if ($realtime > 100) begin if (fast.past_d() !== h_fast) bad_fast++; end else void'(fast.past_d()); end
  always @(posedge clk) if ($realtime > 100) begin if (late.past_d() !== h_late) bad_late++; end else void'(late.past_d());
  initial #3999 begin
    $display("T program: %0d of %0d ticks", p.passes, slow_ticks);
    $display("T interface fast: %0d of %0d ticks, %0d of %0d wrong", fast.passes, fast.ticks, bad_fast, n);
    $display("T interface slow: %0d of %0d ticks, %0d of %0d wrong", late.passes, late.ticks, bad_late, n);
    for (int i = 0; i < 3; i++) $display("T action block %0d: %0d of %0d wrong", i, a.bad[i], a.n[i]);
    $finish;
  end
endmodule
"##;

const PORTS: &str = r#"
// Clock and reset read through an interface port, and a default clocking on one.
`timescale 1ns/10ps
interface bus; logic clk = 0, rst_n = 1; always #5 clk = ~clk; always begin #43 rst_n = 0; #1 rst_n = 1; end endinterface
module block (bus b, input logic slow, input logic [15:0] d);
  default clocking cb @(posedge slow); endclocking
  logic [15:0] h = 'x; always @(posedge b.clk) h <= d;
  int q = 0, n = 0, bad = 0; always @(negedge b.rst_n or posedge b.clk) if (!b.rst_n) q <= 0; else begin n++; if ($past(d) !== h && $realtime > 100) bad++; end
endmodule
module default_on_port (bus b, input logic [15:0] d);
  default clocking cb @(posedge b.clk); endclocking
  function automatic logic [15:0] past_d(); return $past(d); endfunction
  int ticks = 0, passes = 0; always @(posedge b.clk) if ($realtime > 0) ticks++; assert property (1'b1) if ($realtime > 0) passes++;
  logic [15:0] h = 'x; int n = 0, bad = 0; always @(posedge b.clk) begin h <= d; n++; if (past_d() !== h && $realtime > 100) bad++; end
endmodule
module top;
  logic slow = 0; logic [15:0] d = 16'h1111; always #17 slow = ~slow; always #1 d <= #0.5 d * 16'd4093 + 16'd77;
  bus b (); block u (b, slow, d); default_on_port v (b, d);
  initial #3999 begin
    $display("T block: %0d of %0d wrong", u.bad, u.n);
    $display("T default: %0d of %0d ticks, %0d of %0d wrong", v.passes, v.ticks, v.bad, v.n);
    $finish;
  end
endmodule
"#;

const SEQUENCES: &str = r#"
// Sequences and properties without a clock, in modules and in generate blocks with a default clocking each.
`timescale 1ns/1ns
`define BODY(a, b) \
  default clocking cb @(posedge k); endclocking \
  sequence s; a ##1 b; endsequence \
  int right = 0, covered = 0, waited = 0; logic h = 0; always @(posedge k) begin if (h && b) right++; h <= a; end \
  cover property (s) covered++; \
  initial forever begin wait (s.triggered); waited++; @(negedge k); end
module below (input logic k, a, b); `BODY(a, b) endmodule
module top;
  logic clk = 0, slow = 0; always #5 clk = ~clk; always #15 slow = ~slow;
  logic [7:0] d = 8'h35; always @(negedge clk) d <= {d[6:0], d[7] ^ d[5] ^ d[4] ^ d[3]};
  below u (clk, d[0], d[3]); below v (slow, d[0], d[3]);
  for (genvar i = 0; i < 2; i++) begin : g wire k = i ? slow : clk; `BODY(d[0], d[3]) end
`define SHOW(name, i) $display("T %s: %0d matches, %0d covered, %0d waited for", name, i.right, i.covered, i.waited);
  initial #2000 begin `SHOW("module fast", u) `SHOW("module slow", v) `SHOW("generated fast", g[0]) `SHOW("generated slow", g[1]) $finish; end
endmodule
module other; int n = 0; always #7 n++; endmodule
"#;

const NESTED: &str = r#"
// Sampled-value calls inside the operand or the gate of another, read in an always block, a function, an initial block, an always_comb and an assertion of two instances with a clock of their own.
`timescale 1ns/10ps
interface shared (input logic k, input logic [15:0] d);
  default clocking cb @(posedge k); endclocking
  function automatic logic [15:0] past_d(); return $past(d); endfunction
  function automatic logic [15:0] past_past_d(); return $past($past(d)); endfunction
  logic [15:0] h1 = 'x, h2 = 'x; always @(posedge k) begin h1 <= d; h2 <= h1; end
endinterface
module reader (shared s, input logic k, other, input logic [15:0] d);
  default clocking cb @(posedge k); endclocking
  logic [15:0] h1 = 'x, h2 = 'x, o1 = 'x, q6 = 'x, q7 = 'x, q8 = 'x, mem [0:7] = '{16'h12, 16'h35, 16'h77, 16'h1f, 16'h80, 16'h4a, 16'h5c, 16'h99};
  always @(posedge k) begin h1 <= d; h2 <= h1; q6 <= o1; if (h1[0]) q8 <= d; end
  always @(posedge other) begin o1 <= d; q7 <= h1; end
  function automatic logic [15:0] prev(); return $past(d); endfunction
  int n = 0; logic t = 0; always @(posedge k) begin if ($realtime > 200) n++; #0.2 t = ~t; end
`define ROW(i, name, call, want) \
  int b``i = 0, f``i = 0, p``i = 0, c``i = 0, a``i = 0, g``i = 0; logic [15:0] z``i; \
  always @(posedge k) if (call !== (want) && $realtime > 200) b``i++; \
  function automatic logic [15:0] fn``i(); return call; endfunction \
  always @(posedge k) if (fn``i() !== (want) && $realtime > 200) f``i++; \
  initial forever begin @(posedge k); #0.1 if (call !== (want) && $realtime > 200) p``i++; end \
  always_comb z``i = t ? call : call; always @(t) #0.1 if (z``i !== (want) && $realtime > 200) c``i++; \
  assert property (call === (want)) begin if ($realtime > 200) g``i++; end else if ($realtime > 200) a``i++; \
  initial #3990 $display("T %m %s: block %0d function %0d initial %0d comb %0d assertion %0d of %0d", name, b``i, f``i, p``i, c``i, n - g``i, n);
  `ROW(1, "past of past", $past($past(d)), h2)
  `ROW(2, "rose of past", $rose($past(d[3])), h1[3] === 1'b1 && h2[3] !== 1'b1)
  `ROW(3, "past of rose", $past($rose(d[3])), h1[3] === 1'b1 && h2[3] !== 1'b1)
  `ROW(4, "past of sampled", $past($sampled(d)), h1)
  `ROW(5, "past of a sum", $past(d + $past(d)), 16'(h1 + h2))
  `ROW(10, "past of an element", $past(mem[$past(d[2:0])]), mem[h2[2:0]])
  `ROW(9, "past of a function", $past(prev()), h2)
  `ROW(6, "inner clock", $past($past(d, 1, , @(posedge other))), q6)
  `ROW(7, "outer clock", $past($past(d), 1, , @(posedge other)), q7)
  `ROW(8, "gate", $past(d, 1, $past(d[0])), q8)
  int sb = 0, sp = 0; always @(posedge s.k) begin if (s.past_d() !== s.h1 && $realtime > 200) sb++; if (s.past_past_d() !== s.h2 && $realtime > 200) sp++; end
  initial #3990 $display("T %m interface: past %0d past of past %0d", sb, sp);
endmodule
module middle (shared s, input logic k, other, input logic [15:0] d); reader r (s, k, other, d); endmodule
module top;
  logic clk = 0, slow = 0; logic [15:0] d = 16'h1111; always #5 clk = ~clk; always #17 slow = ~slow; always #1 d <= #0.5 d * 16'd4093 + 16'd77;
  shared s (slow, d);
  reader u (s, slow, clk, d);
`ifndef ONE
  middle v (s, clk, slow, d);
`endif
  initial #3999 $finish;
endmodule
"#;

/// The only clocking block of a design isn't its default clocking (§14.12), so
/// it clocks no call (§16.9.3): without a clock, `$past` gives the value of now.
const NO_DEFAULT: &str = r#"
module top;
  logic clk = 0;
  logic [7:0] d = 1;
  always #5 clk = ~clk;
  always @(negedge clk) d <= d + 1;
  clocking cb @(posedge clk); endclocking
  function automatic logic [7:0] past_d(); return $past(d); endfunction
  int n = 0, now = 0;
  always @(posedge clk) begin n++; if (past_d() === d) now++; end
  initial begin
    #130 $display("T %0d of %0d", now, n);
    $finish;
  end
endmodule
"#;

const MODES: [&[(&str, &str)]; 6] = [
    &[],
    &[("XEZIM_COMPILE_METHODS", "0")],
    &[("XEZIM_METHOD_TIER", "0")],
    &[("XEZIM_TWO_STATE", "0")],
    &[("XEZIM_JIT", "1")],
    &[("XEZIM_PURE_EXPRS", "0")],
];

fn design_dir(tag: &str, design: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_clock_scope_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), design).expect("write design");
    dir
}

/// The `T` lines of `design.sv` in `dir`.
fn rows(dir: &Path, env: &[(&str, &str)], args: &[&str]) -> Vec<String> {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(dir)
        .args(["--no-cache", "--simulate", "-s", "top"])
        .args(args)
        .arg("design.sv")
        .envs(env.iter().copied())
        .output()
        .expect("run xezim");
    let text = String::from_utf8_lossy(&out.stdout);
    let rows: Vec<String> = text
        .lines()
        .filter(|l| l.starts_with("T "))
        .map(String::from)
        .collect();
    assert!(
        !rows.is_empty(),
        "{env:?} {args:?}:\n{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    rows
}

/// Every row of `RULES` reads its clock's history.
fn assert_rules(rows: &[String], count: usize, what: &str) {
    assert_eq!(rows.len(), count, "{what}: {rows:#?}");
    for row in rows {
        assert!(row.ends_with(" 0 wrong"), "{what}: {row}");
    }
}

#[test]
fn a_call_takes_its_blocks_clock_before_the_default_clocking() {
    let dir = design_dir("rules", RULES);
    for env in MODES {
        let with = rows(&dir, env, &["+define+DEFAULTS"]);
        assert_rules(&with, 17, &format!("{env:?}, default clocking"));
        let without = rows(&dir, env, &[]);
        assert_rules(&without, 14, &format!("{env:?}, no default clocking"));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A checkpoint carries the clock of each call.
#[test]
fn a_restored_run_keeps_the_clocks() {
    let dir = design_dir("restore", RULES);
    for args in [["--save-at", "1500ns,t.ckpt"], ["--restore", "t.ckpt"]] {
        let rows = rows(&dir, &[], &["+define+DEFAULTS", args[0], args[1]]);
        assert_rules(&rows, 17, args[0]);
    }
    let _ = std::fs::remove_dir_all(dir);
}

const FAST: &str = "400 of 400 ticks, 0 of 5712 wrong";
const SLOW: &str = "118 of 118 ticks, 0 of 5712 wrong";

fn scopes(rest: &[&str]) -> Vec<String> {
    let mut rows = Vec::new();
    for kind in ["leaf", "later", "interface", "generated", "swapped"] {
        rows.push(format!("T {kind} fast: {FAST}"));
        rows.push(format!("T {kind} slow: {SLOW}"));
    }
    rows.push(format!("T second operand slow: {SLOW}"));
    rows.push("T block fast: 0 of 400 wrong".into());
    rows.push("T block slow: 0 of 118 wrong".into());
    rows.extend(rest.iter().map(|r| r.to_string()));
    rows.sort();
    rows
}

#[test]
fn each_scope_has_its_own_default_clocking() {
    let dir = design_dir("scopes", SCOPES);
    for env in MODES {
        let run = |define: &str| {
            let mut rows = rows(&dir, env, &[define]);
            rows.sort();
            rows
        };
        // A nested module takes the one of the module around it (§14.12).
        let nested = format!("T nested: {SLOW}");
        assert_eq!(
            run("+define+NESTED"),
            scopes(&[nested.as_str(), "T nested with its own: 400 of 400 ticks"]),
            "{env:?}"
        );
        // The top module's own stays out of the instances that have one.
        let top = format!("T top slow: {SLOW}");
        assert_eq!(
            run("+define+TOP"),
            scopes(&[
                top.as_str(),
                "T no clock of its own: 118 of 118 ticks",
                "T sequence event: 59 of 59"
            ]),
            "{env:?}"
        );
        for row in run("+define+EDGE=negedge") {
            let n: Vec<&str> = row
                .split([' ', ':'])
                .filter(|w| w.parse::<u32>().is_ok())
                .collect();
            assert!(
                row.contains(" 0 of ") && (n.len() == 2 || n[0] == n[1]),
                "{env:?}: {row}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Conditions, case items, loop bounds and initial values are read where the
/// block runs, so its clock is theirs too. So it is for a call that is the
/// block's only one and sits in an `inside`, a replication, a streaming
/// concatenation or a named argument (rows 1, 2, 17 and 18).
#[test]
fn every_statement_of_a_block_reads_its_clock() {
    let dir = design_dir("forms", FORMS);
    for env in MODES {
        for args in [&["+define+DEFAULTS"][..], &[]] {
            let want: Vec<String> = (0..20).map(|i| format!("T {i}: 0 of 200 wrong")).collect();
            assert_eq!(rows(&dir, env, args), want, "{env:?} {args:?}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Programs and interfaces have their own default clocking, with its edge, and
/// a call in an action block keeps the clock of its assertion.
#[test]
fn programs_interfaces_and_action_blocks_keep_their_clocks() {
    let dir = design_dir("places", PLACES);
    for env in MODES {
        for args in [&["+define+DEFAULTS"][..], &[]] {
            assert_eq!(
                rows(&dir, env, args),
                [
                    "T program: 118 of 118 ticks",
                    "T interface fast: 399 of 399 ticks, 0 of 400 wrong",
                    "T interface slow: 117 of 117 ticks, 0 of 400 wrong",
                    "T action block 0: 0 of 400 wrong",
                    "T action block 1: 0 of 400 wrong",
                    "T action block 2: 0 of 400 wrong",
                ],
                "{env:?} {args:?}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A clock can be a member of an interface port (§25.3).
#[test]
fn clocks_of_an_interface_port_count_like_others() {
    let dir = design_dir("ports", PORTS);
    for env in MODES {
        assert_eq!(
            rows(&dir, env, &[]),
            [
                "T block: 0 of 382 wrong",
                "T default: 400 of 400 ticks, 0 of 400 wrong"
            ],
            "{env:?}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A sequence without a clock takes the default clocking of its module or
/// generate block, also in a design with two top modules (§14.12, §16.9.11).
#[test]
fn sequences_take_the_default_clocking_of_their_scope() {
    let dir = design_dir("sequences", SEQUENCES);
    for env in MODES {
        for args in [&[][..], &["-s", "other"]] {
            assert_eq!(
                rows(&dir, env, args),
                [
                    "T module fast: 47 matches, 47 covered, 47 waited for",
                    "T module slow: 31 matches, 31 covered, 31 waited for",
                    "T generated fast: 47 matches, 47 covered, 47 waited for",
                    "T generated slow: 31 matches, 31 covered, 31 waited for",
                ],
                "{env:?} {args:?}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A call in the operand or the gate of another one is evaluated when the
/// other one takes its sample. It keeps the clock and the history of its own
/// instance then, with one instance of the module and with two (§16.9.3).
#[test]
fn a_call_inside_another_keeps_its_clock_and_history() {
    let dir = design_dir("nested", NESTED);
    for env in MODES {
        for (args, n) in [(&["+define+ONE"][..], 11), (&[], 22)] {
            let rows = rows(&dir, env, args);
            assert_eq!(rows.len(), n, "{env:?} {args:?}");
            for row in rows {
                let (_, counts) = row.split_once(": ").expect("a name and counts");
                let right = "block 0 function 0 initial 0 comb 0 assertion 0 of ";
                assert!(
                    counts.starts_with(right) || counts == "past 0 past of past 0",
                    "{env:?} {args:?}: {row}"
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clocking_block_that_is_no_default_clocks_no_call() {
    let dir = design_dir("none", NO_DEFAULT);
    for env in MODES {
        assert_eq!(rows(&dir, env, &[]), ["T 13 of 13"], "{env:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
