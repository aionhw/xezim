// ============================================================================
// ISSUE 1997 — consolidated MWE for static deferred assertions, plus
// golden-supported cousin shapes that expose TWO independent bugs in the
// deferred-assertion machinery. Every check in this file is deterministic
// across simulators: the net-lag "glitch" shapes are deliberately NOT
// probed (see the BUG 3 note below), so every diff line this file can
// produce is attributable to Bugs 1..2 only.
//
// GOLDEN:  xrun -sv -licqueue mwe.sv                 (sections A..J, L..N)
//          xrun -sv -licqueue -coverage all mwe.sv   (adds section K covers)
// XEZIM:   xezim mwe.sv
//
// ---------------------------------------------------------------------------
// BUG 1: static deferred assertions are
// never re-evaluated after t=0.
//   Module-scope AssertionItems are hoisted into SYNTHETIC INITIAL blocks in
//   three elaboration paths — a mechanism built for concurrent `property`
//   assertions (which register a clocked site and work correctly):
//     xezim-core/src/elaborate/prepare.rs:1222     BodySource::Initial(..)
//     xezim-core/src/elaborate/items.rs:1317       elab.initial_blocks.push(..)
//     xezim-core/src/elaborate/module_body.rs:5074 elab.initial_blocks.push(..)
//   A static deferred assertion (assert #0 / assert final / assume #0 /
//   cover #0, IEEE 1800-2017 §16.4.3) must instead be re-evaluated whenever
//   any element of its expression changes (implicit always-like process).
//   Being in an initial block, it is evaluated exactly ONCE at t=0.
//   Affected sections: A, B, E, F, K, L, M.
//
// BUG 2: repeated execution of the SAME
// deferred-assertion statement inside one time slot collapses to the LAST
// execution.
//   xezim/src/compiler/simulator/clocking.rs:1139-1147
//     let (pid, comb_scope) = if self.settling || self.comb_direct_eval {
//         (usize::MAX, Some(self.m_path()))
//     } else {
//         (self.current_pid, None)
//     };
//     self.deferred_asserts
//         .retain(|d| !(d.pid == pid && d.span == a.span && d.comb_scope == comb_scope));
//   Two distinct over-collapses follow:
//     (a) PROCEDURAL: the settle flags are clear, so `comb_scope` is None and
//         `pid` is the running process — every execution of the same statement
//         by the same process in the same slot deletes its own predecessors.
//         §16.4.2 already provides the correct flush
//         (`flush_deferred_asserts(pid)`), so the supersede should be gated on
//         `comb_scope.is_some()`.                                    (section H)
//     (b) COMB ENTRY: `comb_scope` is the SCOPE `%m` names, not the comb entry.
//         Every always_comb / always_latch / always @* in one scope that
//         executes the same statement (directly or through a task) therefore
//         collapses into ONE report, and a task called from two comb entries
//         in different instances collapses too (the task's DECLARING scope is
//         the key). The key must be the comb entry, not the scope. (section N)
//   Golden reports EVERY execution; xezim reports only the last.
//
// BUG 3 (delta ordering — deliberately NOT probed): an immediate assertion
// inside always_comb can observe the intermediate delta in which the driving
// net has not yet been recomputed. IEEE 1800-2017 §4.7 leaves the order
// between a process and the continuous assignments feeding it unspecified,
// so BOTH orders conform: the reference simulator runs the reading block
// ahead of the net's driver (the failure fires), while Verilator/VCS/Questa
// settle the net first (it never fires) — the #1496 interplay. No check in
// this file depends on either order.
//
// Sections G (G3..G5), I, J are positive controls: xezim already matches
// golden there. They delimit the bugs and guard the fixes against
// over-reporting.
// ============================================================================

// ---------------- Section A: basic static deferred checks (BUG 1) -------------
module sub (
  input logic a,
  input logic b
);
  // IEEE 1800-2017 §16.4.3: should re-evaluate whenever a or b changes.
  chk_eq: assert #0 (a === b)
    else $error("sub mismatch: a=%0b b=%0b at t=%0t", a, b, $time);
endmodule

interface ifc (input logic a, input logic b);
  p14: assert #0 (a === b)
    else $error("B14 IFC FAIL a=%0b b=%0b t=%0t", a, b, $time);
endinterface

checker chk (logic a, logic b);
  p15: assert #0 (a === b)
    else $error("B15 CHK FAIL a=%0b b=%0b t=%0t", a, b, $time);
endchecker

// ---------------- Section E: static deferred in further scopes (BUG 1) --------
// Each of these is a module-scope AssertionItem reached through a DIFFERENT
// elaboration path. All must re-evaluate at t=9.
module e_sub_gen (input logic a, input logic b);
  if (1) begin : g_in_sub
    if (1) begin : g_nested
      e1: assert #0 (a === b)
        else $error("E1 NESTGEN-SUB FAIL a=%0b b=%0b t=%0t", a, b, $time);
    end
  end
endmodule

module e_param #(parameter int W = 4) (input logic [W:0] a, input logic [W:0] b);
  e2: assert #0 (a === b)
    else $error("E2 PARAM-MOD FAIL a=%0d b=%0d t=%0t", a, b, $time);
endmodule

module e_bind_tgt (input logic a, input logic b);
  // E3: the target's own static deferred assertion, in a module that also has
  // a monitor bound into it (E4) — a distinct elaboration path.
  e3: assert #0 (a === b)
    else $error("E3 BIND-TGT FAIL a=%0b b=%0b t=%0t", a, b, $time);
endmodule

module e_bind_mon (input logic a, input logic b);
  e4: assert #0 (a === b)
    else $error("E4 BIND-MON FAIL a=%0b b=%0b t=%0t", a, b, $time);
endmodule

// E6: static deferred whose only read is an always_ff (NBA) output.
module e_nba (input logic d, input logic clk, input logic ref_);
  logic q;                       // no initializer: always_ff owns it
  always_ff @(posedge clk) q <= d;
  e6: assert #0 (q === ref_)
    else $error("E6 NBA-SENS FAIL q=%0b r=%0b t=%0t", q, ref_, $time);
endmodule

// E7: static deferred in a checker that also has a clock input.
checker e_chk_clk (logic a, logic b, logic clk);
  e7: assert #0 (a === b)
    else $error("E7 CHK-CLK FAIL a=%0b b=%0b t=%0t", a, b, $time);
  e7p: assert property (@(posedge clk) a === b)
    else $error("E7P CHK-PROP FAIL t=%0t", $time);
endchecker

// H5 helper: one class whose method holds a single deferred assertion, called
// in a loop from one process (same span, same pid, same time slot).
class h_cls;
  int tag;
  function new(int t);
    tag = t;
  endfunction
  task automatic go(input logic x, input logic y);
    h5: assert #0 (x === y) else $error("H5 CLASS tag=%0d t=%0t", tag, $time);
  endtask
endclass
// ---------------- Section L: static deferred in further scopes (BUG 1) --------
// L1: `default disable iff` must NOT apply to a deferred immediate assertion
//     (§16.15 applies it to concurrent assertions only).
module l_ddi (input logic a, input logic b);
  default disable iff (1'b1);
  l1: assert #0 (a === b)
    else $error("L1 DEFDISABLE a=%0b b=%0b t=%0t", a, b, $time);
endmodule

// L2: a checker with BOTH a default clocking and a default disable iff.
checker l_chk_ddi (logic a, logic b);
  default clocking cb @(posedge a);
  endclocking
  default disable iff (1'b1);
  l2: assert #0 (a === b)
    else $error("L2 CHK-DDI a=%0b b=%0b t=%0t", a, b, $time);
endchecker

// L3: a checker bound into a target module.
checker l_chk_bind (logic a, logic b);
  l3: assert #0 (a === b)
    else $error("L3 BIND-CHK a=%0b b=%0b t=%0t", a, b, $time);
endchecker

module l_bind_tgt (input logic a, input logic b);
endmodule

// L4: per-instance state — two instances, different operands.
module l_per (input logic a, input logic b);
  l4: assert #0 (a === b)
    else $error("L4 PER a=%0b b=%0b t=%0t", a, b, $time);
endmodule

// L5: per-instance state in an interface.
interface l_if_per (input logic a, input logic b);
  l5: assert #0 (a === b)
    else $error("L5 IFPER a=%0b b=%0b t=%0t", a, b, $time);
endinterface

// L6: per-instance state in a checker.
checker l_ck_per (logic a, logic b);
  l6: assert #0 (a === b)
    else $error("L6 CHKPER a=%0b b=%0b t=%0t", a, b, $time);
endchecker

// L8: generate-case.
module l_gen_case (input logic a, input logic b);
  generate
    case (1'b0)
      1'b0: begin : g0
        l8: assert #0 (a === b)
          else $error("L8 GENCASE0 a=%0b b=%0b t=%0t", a, b, $time);
      end
      default: begin : g1
        l8b: assert #0 (a === b)
          else $error("L8B GENCASE1 a=%0b b=%0b t=%0t", a, b, $time);
      end
    endcase
  endgenerate
endmodule

// L9/L10/L11: a module, an interface and a checker instantiated inside a
// generate-for (per-iteration operands).
module l_gen_inst (input logic a, input logic b);
  l9: assert #0 (a === b)
    else $error("L9 GENINST a=%0b b=%0b t=%0t", a, b, $time);
endmodule

interface l_gen_if (input logic a, input logic b);
  l10: assert #0 (a === b)
    else $error("L10 GENIF a=%0b b=%0b t=%0t", a, b, $time);
endinterface

checker l_gen_ck (logic a, logic b);
  l11: assert #0 (a === b)
    else $error("L11 GENCHK a=%0b b=%0b t=%0t", a, b, $time);
endchecker

// L12/L13: $assertoff / $asserton around a static deferred assertion.
module l_off (input logic a, input logic b);
  l12: assert #0 (a === b)
    else $error("L12 OFFON a=%0b b=%0b t=%0t", a, b, $time);
endmodule

module l_off2 (input logic a, input logic b);
  l13: assert #0 (a === b)
    else $error("L13 OFFONLY-SHOULD-NOT-PRINT t=%0t", $time);
endmodule

// L14: a module with a default clocking (no disable iff).
module l_defclk (input logic a, input logic b, input logic clk);
  default clocking cb @(posedge clk);
  endclocking
  l14: assert #0 (a === b)
    else $error("L14 DEFCLK a=%0b b=%0b t=%0t", a, b, $time);
endmodule

// ---------------- Section N: BUG 2(b) — comb-entry collapse -------------------
// One task holding one deferred assertion, called from several comb entries in
// the same scope: xezim keys the supersede on (pid=MAX, span, m_path), so every
// comb entry in the scope collapses into one report.
module n_sub (input logic a, input logic b);
  task automatic tt(input int v);
    n3: assert #0 (a === b) else $error("N3 SUBTASK v=%0d t=%0t", v, $time);
  endtask
  logic en = 1'b0;
  always_comb begin
    if (en) begin
      tt(0);
      tt(1);
    end
  end
endmodule

module n_parent (input logic a, input logic b);
  task automatic pt(input int v);
    n4: assert #0 (a === b) else $error("N4 PARENTTASK v=%0d t=%0t", v, $time);
  endtask
  logic e = 1'b0;
  always_comb begin if (e) pt(0); end
  n_child u_ch (.a(a), .b(b));
endmodule

module n_child (input logic a, input logic b);
  logic e = 1'b0;
  always_comb begin if (e) pt(1); end
endmodule



module tb;
  logic clk = 0;
  always #5 clk = ~clk;          // edges at 5, 15, 25, 35, 45, 55

  logic a = 1'b0, b = 1'b0;
  sub u_sub (.a(a), .b(b));
  ifc u_if (.a(a), .b(b));
  chk u_chk (.a(a), .b(b));

  top_eq: assert #0 (a === b)
    else $error("top mismatch: a=%0b b=%0b at t=%0t", a, b, $time);

  // ---------------- Section B: static deferred cousin shapes (BUG 1) ---------
  // All fail at t>0; xezim reports none of them (evaluated only at t=0).
  assert #0 (a === b)                                   // B1 unlabeled
    else $error("B1 UNLABELED FAIL a=%0b b=%0b t=%0t", a, b, $time);

  if (1) begin : g
    p5: assert #0 (a === b)                             // B2 generate-if
      else $error("B2 GENIF FAIL a=%0b b=%0b t=%0t", a, b, $time);
  end

  for (genvar i = 0; i < 2; i++) begin : gf
    p24: assert #0 (a === b)                            // B3 generate-for
      else $error("B3 GENFOR[%0d] FAIL t=%0t", i, $time);
  end

  p1: assert final (a === b)                            // B4 assert final
    else $error("B4 FINAL FAIL a=%0b b=%0b t=%0t", a, b, $time);

  p2: assume #0 (a === b)                               // B5 assume #0
    else $error("B5 ASSUME FAIL a=%0b b=%0b t=%0t", a, b, $time);

  p16: assert #0 (u_sub.a === u_sub.b)                  // B6 hierarchical refs
    else $error("B6 HIER FAIL t=%0t", $time);

  // B7: function call in expression — sensitivity must include vars read
  //     inside the function (only sel7 changes at t=9).
  logic sel7 = 1'b0;
  logic a7 = 1'b0, b7 = 1'b0;
  function automatic logic f7(input logic x);
    return x ^ sel7;
  endfunction
  p7: assert #0 (f7(a7) === b7)
    else $error("B7 FUNC FAIL a=%0b b=%0b t=%0t", a7, b7, $time);

  // B8: NBA-driven change re-triggers evaluation in the same timestep.
  logic n1 = 1'b0, n2 = 1'b0;
  p18: assert #0 (n1 === n2)
    else $error("B8 NBA FAIL a=%0b b=%0b t=%0t", n1, n2, $time);

  // B9: X-value mismatch at t>0.
  logic x17 = 1'b0, b17 = 1'b0;
  p17: assert #0 (x17 === b17)
    else $error("B9 XVAL FAIL a=%0b b=%0b t=%0t", x17, b17, $time);

  // B10: pass action — pass fires at t=0 (works in xezim), default $error at
  //      t=9 and pass again at t=20 are both missing in xezim.
  p23: assert #0 (a === b)
    $display("B10 PASS t=%0t", $time);

  // B11: deferred report must print argument values captured at QUEUE time
  //      (§16.4.1): c36 changes after the failure is queued but is not in the
  //      expression, so no flush — golden prints c=0.
  logic q1 = 1'b0, q2 = 1'b0, c36 = 1'b0;
  p36: assert #0 (q1 === q2)
    else $error("B11 ARGCAP FAIL c=%0b t=%0t", c36, $time);

  // B12: flush — transient mismatch within one timestep must NOT report
  //      (guards the fix against reporting the t=9 glitch); the stable
  //      mismatch at t=20 MUST report.
  logic f1 = 1'b0, f2 = 1'b0;
  p32: assert #0 (f1 === f2)
    else $error("B12 FLUSH FAIL a=%0b b=%0b t=%0t", f1, f2, $time);

  // B13: X-init failure at t=0 (xezim reports this one — t=0 eval works);
  //      re-failure at t=20 is missing in xezim.
  logic x29;            // X at t=0
  logic b29 = 1'b0;
  p29: assert #0 (x29 === b29)
    else $error("B13 XINIT FAIL a=%0b b=%0b t=%0t", x29, b29, $time);


  // ---------------- Section F: static deferred expression shapes (BUG 1) -----
  // The section-A shapes all use `x === y` on plain logic. These vary the EXPRESSION
  // so that a fix cannot pass by special-casing a simple compare: each must
  // re-evaluate at t=9 when its own operand changes.
  logic   f_src = 1'b0, f_d2 = 1'b1;
  wire    f_w2  = ~f_src;                    // F2: assign-driven wire
  f2a: assert #0 (f_w2 === f_d2)
    else $error("F2 WIRE FAIL w=%0b d=%0b t=%0t", f_w2, f_d2, $time);

  logic [7:0] f_v3 = 8'h00, f_v3b = 8'h00;   // F3: single bit of a vector
  f3: assert #0 (f_v3 === f_v3b)
    else $error("F3 VECTOR FAIL v=%0h r=%0h t=%0t", f_v3, f_v3b, $time);

  logic [3:0] f_arr [0:3];                   // F4: array element
  logic [3:0] f_ref = 4'h0;
  f4: assert #0 (f_arr[2] === f_ref)
    else $error("F4 ARRAY FAIL a=%0h r=%0h t=%0t", f_arr[2], f_ref, $time);

  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } f_st;
  f_st f_s5 = '0, f_t5 = '0;                 // F5: packed-struct field
  f5: assert #0 (f_s5 === f_t5)
    else $error("F5 STRUCT FAIL t=%0t", $time);

  logic [3:0] f_oh = 4'b0001;                // F6: system functions
  f6: assert #0 ($onehot(f_oh))
    else $error("F6 ONEHOT FAIL v=%0b t=%0t", f_oh, $time);
  logic [3:0] f_co = 4'b0000;
  f6b: assert #0 ($countones(f_co) == 0)
    else $error("F6B COUNTONES FAIL v=%0b t=%0t", f_co, $time);
  logic [3:0] f_xu = 4'b0000;
  f6c: assert #0 (!$isunknown(f_xu))
    else $error("F6C ISUNK FAIL v=%0b t=%0t", f_xu, $time);

  logic [1:0] f_x7 = 2'b00, f_y7 = 2'b00;    // F7: == against an X operand
  f7c: assert #0 (f_x7 == f_y7)
    else $error("F7 EQ2 FAIL x=%b y=%b t=%0t", f_x7, f_y7, $time);

  real f_r8 = 1.0;                            // F8: real operand
  f8: assert #0 (f_r8 > 0.5)
    else $error("F8 REAL FAIL r=%f t=%0t", f_r8, $time);

  string f_s9 = "ok";                         // F9: string operand
  f9: assert #0 (f_s9 == "ok")
    else $error("F9 STRING FAIL s=%s t=%0t", f_s9, $time);

  logic f_a10 = 1'b0, f_b10 = 1'b0;           // F10: `let` declaration
  let f_let10 = (f_a10 === f_b10);
  f10: assert #0 (f_let10)
    else $error("F10 LET FAIL a=%0b b=%0b t=%0t", f_a10, f_b10, $time);

  logic f_x11 = 1'b0, f_y11 = 1'b0;           // F11: function w/ default arg
  function automatic logic f_fn11(input logic x, input logic y = 1'b0);
    return x ^ y;
  endfunction
  f11: assert #0 (f_fn11(f_x11) === f_y11)
    else $error("F11 DEFFUNC FAIL x=%0b y=%0b t=%0t", f_x11, f_y11, $time);

  logic f_x12 = 1'b0, f_y12 = 1'b0;           // F12: function w/ static local
  function automatic logic f_fn12(input logic x);
    static logic acc = 1'b0;
    acc = acc ^ x;
    return acc;
  endfunction
  f12: assert #0 (f_fn12(f_x12) === f_y12)
    else $error("F12 STATFUNC FAIL x=%0b y=%0b t=%0t", f_x12, f_y12, $time);

  logic f_se = 1'b1, f_sd = 1'b0, f_sf = 1'b0, f_sg = 1'b0;  // F13: && chain
  f13: assert #0 ((f_se && f_sd) === (f_sf && f_sg))
    else $error("F13 SHORT FAIL t=%0t", $time);

  logic [3:0] f_ins = 4'h2;                   // F14: `inside`
  f14: assert #0 (f_ins inside {[0:3]})
    else $error("F14 INSIDE FAIL v=%0h t=%0t", f_ins, $time);

  localparam int F_LP = 4;                    // F15: localparam-derived width
  logic [F_LP-1:0] f_lpv = '0, f_lpv2 = '0;
  f15: assert #0 (f_lpv === f_lpv2)
    else $error("F15 LOCALPARAM FAIL t=%0t", $time);

  logic f_f18 = 1'b0, f_g18 = 1'b0;           // F16: #0 and final side by side
  f16a: assert #0 (f_f18 === f_g18)
    else $error("F16A HASH0 t=%0t", $time);
  f16b: assert final (f_f18 === f_g18)
    else $error("F16B FINAL t=%0t", $time);

  logic f_r19en = 1'b0;                       // F17: generate loop, per-iter
  for (genvar fgi = 0; fgi < 3; fgi++) begin : gf19
    logic [1:0] f_va, f_vb;
    assign f_va = (fgi == 1 && f_r19en) ? 2'b01 : 2'b00;
    assign f_vb = 2'b00;
    f17: assert #0 (f_va === f_vb)
      else $error("F17 GENLOOP[%0d] FAIL t=%0t", fgi, $time);
  end

  logic f_s13a = 1'b0, f_s13b = 1'b0;         // F18: hierarchical operand
  f_sub13 u_f13 (.pa(f_s13a), .pb(f_s13b));
  f18: assert #0 (u_f13.pa === u_f13.pb)
    else $error("F18 HIER2 FAIL t=%0t", $time);

  logic f_c19 = 1'b0, f_c20 = 1'b0;           // F19: ternary operand
  logic f_csel = 1'b0;
  f19: assert #0 ((f_csel ? f_c19 : f_c20) === 1'b0)
    else $error("F19 TERNARY FAIL sel=%0b t=%0t", f_csel, $time);


  // ---------------- Section H: BUG 2 — loop collapse (procedural deferred) ---
  // Golden reports EVERY execution of a deferred assertion statement; xezim
  // keeps only the LAST one per (pid, span, comb_scope) — see
  // xezim/src/compiler/simulator/clocking.rs:1144-1147.
  // H1..H5, H7 are the bug; H6/H8 are positive controls that must NOT change.
  logic h_x = 1'b1, h_y = 1'b0;
  logic [2:0] h_arr = 3'b000;
  int h_k = 0;
  h_cls h_obj;

  // H6 (control): three DISTINCT statements in one slot -> all three report.
  initial begin
    #10;
    h6a: assert #0 (h_x === h_y) else $error("H6A t=%0t", $time);
    h6b: assert #0 (h_x === h_y) else $error("H6B t=%0t", $time);
    h6c: assert #0 (h_x === h_y) else $error("H6C t=%0t", $time);
  end

  // H1: for loop — golden prints k=0,1,2; xezim prints only k=2.
  initial begin
    #10;
    for (int k = 0; k < 3; k++) begin
      h1: assert #0 (h_x === h_y) else $error("H1 FOR k=%0d t=%0t", k, $time);
    end
  end

  // H2: while loop.
  initial begin
    #10;
    h_k = 0;
    while (h_k < 3) begin
      h2: assert #0 (h_x === h_y) else $error("H2 WHILE k=%0d t=%0t", h_k, $time);
      h_k++;
    end
  end

  // H3: foreach loop.
  initial begin
    #10;
    foreach (h_arr[i]) begin
      h3: assert #0 (h_x === h_y) else $error("H3 FOREACH i=%0d t=%0t", i, $time);
    end
  end

  // H4: repeat loop.
  initial begin
    #10;
    repeat (3) begin
      h4: assert #0 (h_x === h_y) else $error("H4 REPEAT t=%0t", $time);
    end
  end

  // H5: one class method called in a loop (same span, same pid, same slot).
  initial begin
    #10;
    h_obj = new(0);
    for (h_k = 0; h_k < 3; h_k++) begin
      h_obj = new(h_k);
      h_obj.go(h_x, h_y);
    end
  end

  // H7: nested loops — golden prints 4 reports, xezim only i=1 j=1.
  initial begin
    #10;
    for (int i = 0; i < 2; i++) begin
      for (int j = 0; j < 2; j++) begin
        h7: assert #0 (h_x === h_y)
          else $error("H7 NEST i=%0d j=%0d t=%0t", i, j, $time);
      end
    end
  end

  // H8 (control): the SAME statement text in three SEPARATE processes.
  initial begin #10; h8a: assert #0 (h_x === h_y) else $error("H8A t=%0t", $time); end
  initial begin #10; h8b: assert #0 (h_x === h_y) else $error("H8B t=%0t", $time); end
  initial begin #10; h8c: assert #0 (h_x === h_y) else $error("H8C t=%0t", $time); end

  // ---------------- Section G: immediate-assertion sensitivity contexts ------
  // Positive controls: xezim already matches golden in every procedural
  // context. The net-lag glitch shapes (always_comb / an explicit event
  // list) are deliberately absent — that ordering is a §4.7 race; see the
  // header note.
  // G3: always_latch — must fire only while the latch is enabled.
  logic g_le = 1'b0, g_la = 1'b0, g_lb = 1'b0;
  always_latch begin
    if (g_le) begin
      g3: assert (g_la === g_lb)
        else $error("G3 LATCH FAIL t=%0t", $time);
    end
  end

  // G4: always_ff — fires once per clock edge.
  logic g_fa = 1'b0, g_fb = 1'b0;
  always_ff @(posedge clk) begin
    g4: assert (g_fa === g_fb)
      else $error("G4 FF FAIL t=%0t", $time);
  end

  // G5: only the ACTION block reads g_y5, so g_y5 must NOT add sensitivity.
  logic g_x5 = 1'b1;   // expression false -> fails once at t=0
  logic g_y5 = 1'b0;   // read only by the action block
  always_comb begin
    g5: assert (g_x5 == 1'b0)
      else $error("G5 ACTIONREAD y=%0b t=%0t", g_y5, $time);
  end


  // ---------------- Section I: procedural deferred controls (match golden) ---
  // The procedural deferred machinery itself is correct in xezim: severities,
  // $sampled, control flow, task/function actions, $assertoff/$asserton.
  logic i_a = 1'b1, i_b = 1'b0;
  int   i_tcv = 0;

  task automatic i_tk(input int v);
    $display("I-TASKCALL v=%0d t=%0t", v, $time);
  endtask

  function automatic bit i_fn(input logic x, input logic y);
    i_fn = (x === y);
  endfunction

  initial begin
    #10;
    i1: assert #0 (i_a === i_b) else $warning("I1 WARN t=%0t", $time);
    i2: assert #0 (i_a === i_b) else $info("I2 INFO t=%0t", $time);
    i3: assert #0 (i_a === i_b) else $display("I3 DISPLAYFAIL t=%0t", $time);
    i4: assert #0 (i_a === i_b) else $display("I4 DISPLAYFAIL t=%0t", $time);
    if (i_a) begin
      if (!i_b) begin
        i4a: assert #0 (i_a === i_b) else $error("I4 IFNEST t=%0t", $time);
      end
    end
    fork
      i5: assert #0 (i_a === i_b) else $error("I5 FORK t=%0t", $time);
    join
    i6: assert #0 (i_fn(i_a, i_b)) else $error("I6 FUNC t=%0t", $time);
    i_tcv = 7;
    i7: assert #0 (i_a === i_b) else i_tk(i_tcv);   // action = task call
    i8: assert #0 (i_a === i_b)
      else $error("I8 SAMPLED a=%0b t=%0t", $sampled(i_a), $time);
  end

  // $assertoff / $asserton around a procedural deferred assertion.
  initial begin
    #10;
    $assertoff(0, tb);
    i9a: assert #0 (i_a === i_b)
      else $error("I9A SUPPRESSED-SHOULD-NOT-PRINT t=%0t", $time);
    $asserton(0, tb);
    i9b: assert #0 (i_a === i_b) else $error("I9B SHOULD-PRINT t=%0t", $time);
  end

  // ---------------- Section J: concurrent-assertion cousins (match golden) ---
  logic rst = 1'b1;
  logic j_a = 1'b0, j_b = 1'b0, j_v = 1'b0;

  j1: assert property (@(posedge clk) disable iff (rst) j_a === j_b)
    else $error("J1 DISABLEIFF t=%0t", $time);

  default disable iff (rst);
  j2: assert property (@(posedge clk) j_a === j_b)
    else $error("J2 DEFDISABLE t=%0t", $time);

  j3: assume property (@(posedge clk) disable iff (rst) j_a === j_b)
    else $error("J3 ASSUMEPROP t=%0t", $time);

  j4: assert property (@(posedge clk) disable iff (rst) (j_a == 1'b1) |-> (j_b == 1'b1))
    else $error("J4 IMPL t=%0t", $time);

  j5: assert property (@(posedge clk) disable iff (rst) (j_a == 1'b1) |=> (j_b == 1'b1))
    else $error("J5 IMPL2 t=%0t", $time);

  j6: assert property (@(posedge clk) disable iff (rst) $past(j_a) |-> j_a === j_b)
    else $error("J6 PAST t=%0t", $time);

  property j_p7(x, y);
    @(posedge clk) disable iff (rst) x === y;
  endproperty
  j7: assert property (j_p7(j_a, j_b))
    else $error("J7 NAMEDPROP t=%0t", $time);

  j8: assert property (@(posedge clk) disable iff (rst) j_a |-> ##[1:2] j_b)
    else $error("J8 BDDELAY t=%0t", $time);

  j9: assert property (@(posedge clk) disable iff (rst) j_a |-> (j_b [*2]))
    else $error("J9 REPEAT t=%0t", $time);

  j10: assert property (@(posedge clk) disable iff (rst) j_a |-> first_match(##[1:3] j_b))
    else $error("J10 FIRSTMATCH t=%0t", $time);

  j11: assert property (@(posedge clk) disable iff (rst) not (j_a && j_b))
    else $error("J11 NOT t=%0t", $time);

  j12: assert property (@(posedge clk) disable iff (rst) (j_a |-> j_b) and (j_v |-> j_v))
    else $error("J12 AND t=%0t", $time);

  // (s_eventually is deliberately NOT probed: golden reports a strong-operator
  // failure only through its own end-of-simulation ASRTST message and never
  // runs the user action block, so it is not a clean message-level comparison.)

  // disable iff with an X/Z guard: both simulators treat it as abort-true and
  // still report — pinned so a fix does not "improve" this away.
  logic j_gx = 1'bx, j_gz = 1'bz;
  j14: assert property (@(posedge clk) disable iff (j_gx) j_a === j_b)
    else $error("J14 XGUARD t=%0t", $time);
  j15: assert property (@(posedge clk) disable iff (j_gz) j_a === j_b)
    else $error("J15 ZGUARD t=%0t", $time);

  // $assertoff on a sub-instance must stop its CONCURRENT assertions.
  j_off u_joff (.x(j_a), .y(j_b), .c(clk));

  // ---------------- Section C: positive controls ----------------
  // C1 concurrent assert property — clocked site, works in xezim.
  c_prop: assert property (@(posedge clk) a === b)
    else $error("C1 PROP FAIL a=%0b b=%0b t=%0t", a, b, $time);

  // C3: static deferred failing at t=0 — xezim reports (t=0 eval works).
  logic z0 = 1'b1;
  c3: assert #0 (z0 === b)
    else $error("C3 T0 FAIL a=%0b b=%0b t=%0t", z0, b, $time);

  // ---------------- Section K: static cover cousin (golden needs -coverage all)
  // xrun only EXECUTES cover action blocks when coverage is enabled, so K1 is
  // silent in the plain `xrun -sv` flow for BOTH simulators; run golden with
  // `-coverage all` to compare it. Golden then fires it at t=9, xezim never
  // (same Bug-1 root cause: the static cover is hoisted into an initial block,
  // and `a !== b` is false at t=0).
  //
  // Concurrent `cover property` / `cover sequence` are deliberately NOT probed
  // here: golden executes a cover-property action block exactly ONCE per
  // simulation while xezim executes it on every matching attempt, and xezim
  // codifies that choice in tests/misc/sva_action_firing.rs. It is a separate,
  // arguable divergence, tracked separately.
  k1: cover #0 (a !== b)
    $display("K1 COVERED t=%0t", $time);

  // ---------------- Section D: (deliberately empty) ---------------------------
  // The delta-ordering probe (an immediate assertion in always_comb observing
  // a lagging net) is a §4.7 race — see the header note — and is not probed.

  // ---------------- Section L: static deferred in further scopes (BUG 1) ------
  // Every one of these prints in golden at t=9 and is silent in xezim.
  logic l_a2 = 1'b0, l_b2 = 1'b0;      // second operand pair for per-instance
  l_ddi      u_l1  (.a(a), .b(b));
  l_chk_ddi  u_l2  (.a(a), .b(b));
  l_bind_tgt u_l3t (.a(a), .b(b));
  bind l_bind_tgt l_chk_bind u_l3 (.a(a), .b(b));
  l_per      u_l4a (.a(a), .b(b));
  l_per      u_l4b (.a(l_a2), .b(l_b2));
  l_if_per   u_l5a (.a(a), .b(b));
  l_if_per   u_l5b (.a(l_a2), .b(l_b2));
  l_ck_per   u_l6a (.a(a), .b(b));
  l_ck_per   u_l6b (.a(l_a2), .b(l_b2));
  for (genvar lgi = 0; lgi < 2; lgi++) begin : l7g
    logic ga, gb;
    assign ga = (lgi == 1) ? a : 1'b0;
    assign gb = 1'b0;
    l7: assert #0 (ga === gb)
      else $error("L7 GENPER[%0d] t=%0t", lgi, $time);
  end
  l_gen_case u_l8 (.a(a), .b(b));
  for (genvar lgi2 = 0; lgi2 < 2; lgi2++) begin : l9g
    logic ga, gb;
    assign ga = (lgi2 == 1) ? a : 1'b0;
    assign gb = 1'b0;
    l_gen_inst u_l9  (.a(ga), .b(gb));
    l_gen_if   u_l10 (.a(ga), .b(gb));
    l_gen_ck   u_l11 (.a(ga), .b(gb));
  end
  l_off   u_l12 (.a(a), .b(b));
  l_off2  u_l13 (.a(a), .b(b));
  l_defclk u_l14 (.a(a), .b(b), .clk(clk));

  // L12/L13: $assertoff at t=0; $asserton for L12 only at t=8.
  initial begin
    $assertoff(0, u_l12);
    $assertoff(0, u_l13);
    #8 $asserton(0, u_l12);
  end

  // ---------------- Section M: static deferred expression shapes (BUG 1) ------
  // Each must re-evaluate at t=9 when its own operand changes; xezim reports
  // none of them (evaluated only at t=0).
  typedef enum logic [1:0] {M_E0, M_E1, M_E2} m_e_t;
  m_e_t m_e1 = M_E0, m_e2 = M_E0;
  m1: assert #0 (m_e1 === m_e2)
    else $error("M1 ENUM t=%0t", $time);

  typedef union packed { logic [3:0] v; logic [3:0] w; } m_u_t;
  m_u_t m_u1 = '0, m_u2 = '0;
  m2: assert #0 (m_u1 === m_u2)
    else $error("M2 UNION t=%0t", $time);

  typedef struct { logic [3:0] a; logic [3:0] b; } m_us_t;
  m_us_t m_us1 = '{default:'0}, m_us2 = '{default:'0};
  m3: assert #0 (m_us1.a === m_us2.a)
    else $error("M3 USTRUCT t=%0t", $time);

  class m_c_t; int v; endclass
  m_c_t m_ch = null;
  m4: assert #0 (m_ch == null)
    else $error("M4 HANDLE t=%0t", $time);

  int m_q[$];
  m5: assert #0 (m_q.size() == 0)
    else $error("M5 QSIZE t=%0t", $time);

  int m_da[];
  m6: assert #0 (m_da.size() == 0)
    else $error("M6 DASIZE t=%0t", $time);

  int m_aa[int];
  m7: assert #0 (m_aa.size() == 0)
    else $error("M7 AASIZE t=%0t", $time);

  int m_n8 = 8;
  m8: assert #0 ($clog2(m_n8) == 3)
    else $error("M8 CLOG2 t=%0t", $time);

  logic [3:0] m_v9 = 4'h0;
  m9: assert #0 ($signed(m_v9) == 0)
    else $error("M9 SIGNED t=%0t", $time);
  m10: assert #0 ($unsigned(m_v9) == 0)
    else $error("M10 UNSIGNED t=%0t", $time);

  logic [3:0] m_v11 = 4'b0000;
  m11: assert #0 ($onehot0(m_v11))
    else $error("M11 ONEHOT0 t=%0t", $time);
  m12: assert #0 ($countbits(m_v11, '1) == 0)
    else $error("M12 COUNTBITS t=%0t", $time);

  real m_r13 = 1.0;
  m13: assert #0 (m_r13 > 0.5)
    else $error("M13 REAL t=%0t", $time);
  shortreal m_sr14 = 1.0;
  m14: assert #0 (m_sr14 > 0.5)
    else $error("M14 SHORTREAL t=%0t", $time);
  realtime m_rt15 = 1.0;
  m15: assert #0 (m_rt15 > 0.5)
    else $error("M15 REALTIME t=%0t", $time);

  int m_arr16[3] = '{1, 2, 3};
  m16: assert #0 (m_arr16.sum() == 6)
    else $error("M16 ARRSUM t=%0t", $time);

  string m_s17 = "abc";
  m17: assert #0 (m_s17.len() == 3)
    else $error("M17 STRLEN t=%0t", $time);

  time m_t18 = 0;
  m18: assert #0 (m_t18 == 0)
    else $error("M18 TIMEVAR t=%0t", $time);

  logic [3:0] m_v19 = 4'h0;
  m19: assert #0 ($sformatf("%0d", m_v19) == "0")
    else $error("M19 SFORMATF t=%0t", $time);

  int m_i20 = 0;
  m20: assert #0 ($itor(m_i20) == 0.0)
    else $error("M20 ITOR t=%0t", $time);
  real m_r21 = 1.0;
  m21: assert #0 ($rtoi(m_r21) == 1)
    else $error("M21 RTOI t=%0t", $time);
  m22: assert #0 ($sqrt(m_r21) == 1.0)
    else $error("M22 SQRT t=%0t", $time);
  m23: assert #0 ($pow(m_r21, 2.0) == 1.0)
    else $error("M23 POW t=%0t", $time);

  // ---------------- Section N: BUG 2(b) — comb-entry collapse ------------------
  // The supersede at clocking.rs:1146 keys on (pid=MAX, span, m_path), so every
  // comb entry in one scope that executes the same statement collapses into a
  // single report. Golden reports one per execution.
  logic n_a = 1'b0, n_b = 1'b0;
  logic n_e1 = 1'b0, n_e2 = 1'b0;
  task automatic n_t(input int v);
    n1: assert #0 (n_a === n_b) else $error("N1 SAMESCOPE v=%0d t=%0t", v, $time);
  endtask
  // N1: two always_comb blocks in the same scope calling the same task.
  always_comb begin if (n_e1) n_t(0); end
  always_comb begin if (n_e2) n_t(1); end

  // N2: mixed always_latch / always @* / always_comb, all in one scope.
  logic n_e3 = 1'b0, n_e4 = 1'b0;
  task automatic n_t2(input int v);
    n2: assert #0 (n_a === n_b) else $error("N2 MIXED v=%0d t=%0t", v, $time);
  endtask
  always_latch begin if (n_e3) n_t2(10); end
  always_latch begin if (n_e4) n_t2(11); end
  always @* begin if (n_e3) n_t2(20); end
  always @* begin if (n_e4) n_t2(21); end
  always_comb begin if (n_e3) n_t2(30); end
  always_comb begin if (n_e4) n_t2(31); end

  // N3: a sub-module task called twice from one always_comb.
  n_sub u_n3 (.a(n_a), .b(n_b));

  // N4: a parent task called from the parent's and the child's always_comb.
  n_parent u_n4 (.a(n_a), .b(n_b));

  // N5: a for loop inside one always_comb.
  logic n_e5 = 1'b0;
  always_comb begin
    if (n_e5) for (int k = 0; k < 3; k++) n_t(100 + k);
  end

  // N6 (control): a case inside one always_comb — only one branch executes.
  logic n_e6 = 1'b0, n_sel = 1'b0;
  always_comb begin
    if (n_e6) begin
      case (n_sel)
        1'b0: n_t(200);
        default: n_t(201);
      endcase
    end
  end

  // N7 (control): always_ff calling the same task — a real process, distinct pid.
  always_ff @(posedge clk) begin
    if (n_e6) n_t(300);
  end

  // N8 (control): an initial block calling the same task — comb_scope is None.
  initial begin
    #10;
    n_t(400);
  end

  // N9 (control): ONE always_comb re-executing in one slot — the supersede is
  // correct here (golden also reports once).
  logic n_d = 1'b0, n_x = 1'b1, n_y = 1'b0;
  logic n_w1;
  always_comb begin
    n9: assert #0 (n_x === n_y) else $error("N9 FAILFAIL t=%0t", $time);
    n_w1 = n_d;
  end

  // N10 (control): fail then pass in one slot — superseded, no report.
  logic n_w2;
  always_comb begin
    n_w2 = n_d;
    n10: assert #0 (n_w2 === n_d)
      else $error("N10 FAILPASS-SHOULD-NOT-PRINT t=%0t", $time);
  end




  // ---------------- Clock and E-section operands ----------------
  logic [4:0] e2a = 5'd0, e2b = 5'd0;
  logic       e6d = 1'b0;
  e_sub_gen u_e1 (.a(a), .b(b));
  e_param   #(.W(4)) u_e2 (.a(e2a), .b(e2b));
  e_nba     u_e6 (.d(e6d), .clk(clk), .ref_(1'b0));
  e_chk_clk u_e7 (.a(a), .b(b), .clk(clk));
  bind e_bind_tgt e_bind_mon u_e4 (.a(a), .b(b));

  // ---------------- Stimulus ----------------
  initial begin
    #7;
    rst = 1'b0;   // release the disable iff (rst) guards in section J / E7
    #2;
    // Section A / B
    a    = 1'b1;   // A1/A2/B1..B6, B10, K1 fail at t=9
    sel7 = 1'b1;   // B7 fails at t=9 (variable read inside the function)
    x17  = 1'bx;   // B9 fails at t=9
    n1  <= 1'b1;   // B8 fails at t=9 (NBA update)
    q1   = 1'b1;   // B11 queues at t=9 (c36 still 0)
    f1   = 1'b1;   // B12 transient starts
    x29  = 1'b0;   // B13 recovers at t=9
    #0;
    f1   = 1'b0;   // B12 transient ends -> flushed, no report at t=9
    c36  = 1'b1;   // B11: not in expression -> no flush; report prints c=0
    // Section E
    e2a  = 5'd1;   // E2 fails at t=9
    e6d  = 1'b1;   // E6 fails at the next posedge (NBA through always_ff)
    // Section F
    f_src  = 1'b1;     // F2
    f_v3[3] = 1'b1;    // F3
    f_arr[2] = 4'hF;   // F4
    f_s5.hi  = 4'h5;   // F5
    f_oh   = 4'b0011;  // F6
    f_co   = 4'b0100;  // F6B
    f_xu   = 4'b01x0;  // F6C
    f_x7   = 2'b0x;    // F7
    f_r8   = 0.25;     // F8
    f_s9   = "no";     // F9
    f_a10  = 1'b1;     // F10
    f_x11  = 1'b1;     // F11
    f_x12  = 1'b1;     // F12
    f_sd   = 1'b1;     // F13
    f_ins  = 4'h9;     // F14
    f_lpv  = 4'hA;     // F15
    f_f18  = 1'b1;     // F16
    f_r19en = 1'b1;    // F17
    f_s13a = 1'b1;     // F18
    f_csel = 1'b1;     // F19
    f_c19  = 1'b1;     // F19
    // Section G
    g_le = 1'b1;   // G3 latch enabled
    g_la = 1'b1;   // G3: la(1) != lb(0)
    g_fa = 1'b1;   // G4 fires on every posedge from here
    j_a  = 1'b1;   // J1..J15, K2, K3
    // Section L
    l_a2 = 1'b1;   // L4b/L5b/L6b second instance fails at t=9
    // Section M
    m_e1 = M_E1; m_u1.v = 4'h1; m_us1.a = 4'h1; m_ch = new(); m_q.push_back(1);
    m_da = new[1]; m_aa[0] = 1; m_n8 = 9; m_v9 = 4'h1; m_v11 = 4'b0011;
    m_r13 = 0.25; m_sr14 = 0.25; m_rt15 = 0.25; m_arr16[0] = 0; m_s17 = "abcd";
    m_t18 = 1; m_v19 = 4'h1; m_i20 = 1; m_r21 = 4.0;
    // Section N
    n_a = 1'b1;                    // the shared failing operand
    n_e1 = 1'b1; n_e2 = 1'b1;      // N1
    n_e3 = 1'b1; n_e4 = 1'b1;      // N2
    n_e5 = 1'b1;                   // N5
    n_e6 = 1'b1; n_sel = 1'b1;     // N6/N7
    n_d = 1'b1;                    // N9/N10

    #1;            // t=10: enable the sub-module comb entries (N3/N4)
    u_n3.en = 1'b1;
    u_n4.e = 1'b1;
    u_n4.u_ch.e = 1'b1;
    #10;           // t=20
    b    = 1'b1;   // B10 pass fires at t=20
    f1   = 1'b1;   // B12 stable mismatch -> report at t=20
    x29  = 1'b1;   // B13 re-fails at t=20
    #8;
    $assertoff(0, u_joff);   // J-OFF must go silent from here
    #32;
    $finish;
  end

  // C2: procedural deferred assertion inside an initial block — works in
  //     xezim (fails at t=15, a=1 b=0).
  initial begin
    #15;
    c2: assert #0 (a === b)
      else $error("C2 PROC FAIL a=%0b b=%0b t=%0t", a, b, $time);
  end

  final begin
    i10: assert #0 (i_a === i_b) else $error("I10 FINAL t=%0t", $time);
  end
endmodule

// ---------------- helper declarations ----------------
module f_sub13 (input logic pa, input logic pb);
endmodule

module j_off (input logic x, input logic y, input logic c);
  j_off_p: assert property (@(posedge c) x === y)
    else $error("J-OFF PROP t=%0t", $time);
endmodule

