//
// Sections:
//   SECTION 1  scope attribution, compiled vs interpreted     (A*, K*)
//   SECTION 2  always_* callees                               (F*)
//   SECTION 3  $assertcontrol identity                        (CTL01-09)
//   SECTION 4  fork-after-deferred cousin                     (FD_*)
//   SECTION 5  AssertImm predicate semantics #1954/#1955      (DE*, WO*)
//   SECTION 6  exotic callee shapes                           (X01-X08)
//   SECTION 7  bind scope / inliner boundary                  (B*, I*)
//
// Checking model — deliberately NOT in the SV file:
//   * the design only EMITS: assertion reports ($assert /
//     $assume / $error), one "STIM" sanity line and one "STATE name=value"
//     line per observable counter, all printed at #100 after every
//     section has settled.
//   * run.bash runs the simulator — xrun writes the log itself through its
//     -l option; xezim's stdout is redirected to the same file — waits for
//     it to exit, then parses the complete log with grep/awk and prints
//     "TEST_PASS" or "TEST_FAIL count=N".

`default_nettype none

// ---------------------------------------------------------------------------
// No scenario selectors: every section runs in the single default invocation.
// ---------------------------------------------------------------------------


// ===========================================================================
// SECTION 1 — scope attribution, compiled vs interpreted
// ===========================================================================

package cpkg;
  // B1: a package function's assertion belongs to the package.
  function automatic void pkg_fn(input int v);
    assert (v != 21);
  endfunction

  // B4 (cousin): a package function that calls ANOTHER package function.
  function automatic void pkg_inner(input int v);
    assert (v != 22);
  endfunction
  function automatic void pkg_outer(input int v);
    for (int i = 0; i < 4; i++) if (i == 3) pkg_inner(v);
  endfunction
endpackage

// B2: an interface is a scope of its own.
interface ifc;
  function automatic void c(input int v);
    assert (v != 30);
  endfunction
endinterface

class cls;
  // B3: a class method's assertion belongs to the class.
  function void m(input int v);
    assert (v != 31);
  endfunction
endclass

// ===========================================================================
// SECTION 5 ($unit half) — AssertImm predicate semantics (#1954 / #1955).
// ===========================================================================

// DE2 (#1954 cousin): a class-method predicate in a compiled always block.
// tick() bumps `count` and returns 1 (the assertion never fails, so DE2 adds
// no report; the double-evaluation shows up in `count` alone).
class de_cls;
  int count = 0;
  function bit tick();
    count = count + 1;
    return 1;
  endfunction
endclass

// WO1/WO2 (#1955): the issue's own callee shape — a writing predicate
// (this.count++) inside a class method.  WO1 runs it 500x with assertions
// off (count must stay 0: S20.12 forbids evaluating an off assertion's
// predicate); WO2 runs it 10x with them on (count must reach 10).  The
// predicate is always true, so neither adds a report.
// NOTE: this class must stay at $unit and be called from a plain initial
// repeat-loop — moving it into a module makes xezim interpret the method
// (which already honours the control check) and the bug stops reproducing.
class wo_cls;
  int count = 0;
  function void m();
    assert (this.count++ >= 0);
  endfunction
endclass

// WO6 (#1955 kill cousin): the same writing-predicate shape in `assume`
// flavor, run under $assertkill instead of $assertoff.  Like wo_cls it must
// stay at $unit and be called from a plain initial repeat-loop.
class wo_kcls;
  int count = 0;
  function void am();
    assume (this.count++ >= 0);
  endfunction
endclass

// ===========================================================================
// SECTION 6 — X01: a $unit-scope function callee (unique leaf `ufn`).
// xrun attributes its assertion to the compilation unit (canonical `ufn`);
// buggy xezim renders it caller-relative (`top.ufn`) on BOTH the compiled
// loop path and the interpreter (fork body) path.
// ===========================================================================
function automatic void ufn(input int v);
  assert (v != 41);
endfunction

// ===========================================================================
// SECTION 6 — X07: a $unit-scope TASK callee (unique leaf `utn`), and X08: a
// static class method (`S::sf`).  Both resolve to $unit on xrun (canonical
// `utn` / `S.sf`); buggy xezim renders them caller-relative (`top.utn` /
// `top.S.sf`) — the same $unit-entry family as X01.
// ===========================================================================
task automatic utn(input int v);
  assert (v != 47);
endtask

class S;
  static function void sf(input int v);
    assert (v != 48);
  endfunction
endclass

module leaf;
  function automatic void f_bare(input int v);           // A01 / K01
    assert (v != 3);
  endfunction

  function automatic void f_assume(input int v);         // A02 / K02
    assume (v != 4);
  endfunction

  function automatic void f_lbl(input int v);            // A03 / K03
    mylbl: assert (v != 5);
  endfunction

  function automatic void f_blk(input int v);            // A04 / K04
    begin : inner
      assert (v != 6);
    end
  endfunction

  function automatic void f_blklbl(input int v);         // A05 / K05
    begin : inner
      mylbl: assert (v != 7);
    end
  endfunction

  function automatic void f_two(input int v);            // A06 / K06
    assert (v != 8);
    assert (v != 9);
  endfunction

  function automatic void f_if(input int v);             // A07 / K07
    if (v > 1)
      assert (v != 10);
  endfunction

  function automatic void f_inner(input int v);          // A08 (via f_outer)
    assert (v != 11);
  endfunction

  function automatic void f_outer(input int v);          // A08
    f_inner(v);
  endfunction

  function automatic void f_shared(input int v);         // A09 / K09
    assert (v != 12);
  endfunction

  // --- controls: these force a fallback, so the scope is already right ----
  task automatic k_task(input int v);                    // K11
    assert (v != 13);
  endtask

  function automatic void k_deferred(input int v);       // K12
    assert #0 (v != 14);
  endfunction

  function automatic void k_final(input int v);          // K13
    // `assert final` is xezim-only (xrun warns "not supported" and never
    // fires it), so use the portable deferred form: same Rejection-region
    // scope-attribution concern, fires on both tools with no +define.
    assert #0 (v != 15);
  endfunction

  function automatic void k_error(input int v);          // K14 severity task
    if (v == 16) $error("MARK k_error");
  endfunction

  function automatic void k_percentm(input int v);       // K15 %m in a display
    if (v == 17) $display("MARK k_percentm %m");
  endfunction

  function automatic void k_cover(input int v);          // K16 cover in callee
    cover (v == 18);
  endfunction
endmodule

// A10: the callee lives one instance level deeper than the caller.
module mid;
  leaf deep();
endmodule

// K17: a generate-block callee (already correct — must stay correct).
module genhost;
  for (genvar gi = 0; gi < 1; gi++) begin : gb
    function automatic void gh_c(input int v);
      assert (v != 19);
    endfunction
  end
endmodule

// K27 (cousin control): a generate-if callee.
module genif;
  if (1) begin : gif
    function automatic void gi_c(input int v);
      assert (v != 23);
    endfunction
  end
endmodule

// K28 (cousin control): a generate-case callee.  The call path has more than
// one segment, so the inliner refuses it and the interpreter scopes it.
module gencase;
  case (1)
    1: begin : gcs
      function automatic void gc_c(input int v);
        assert (v != 24);
      endfunction
    end
    default: begin : gdf
      function automatic void gc_d(input int v);
        assert (v != 25);
      endfunction
    end
  endcase
endmodule

// ===========================================================================
// SECTION 2 — always_comb / always_ff / always_latch callees.
// Distinct leaf names from section 1 (af_bare / apkg_fn / aif_c / acls_m) so
// the inliner cannot bind these calls to section 1's bodies.
// ===========================================================================

package apkg;
  function automatic void apkg_fn(input int v);          // F03
    assert (v != 51);
  endfunction
endpackage

interface aifc;
  function automatic void aif_c(input int v);            // F05
    assert (v != 52);
  endfunction
endinterface

class acls;
  function void acls_m(input int v);                     // F04
    assert (v != 53);
  endfunction
endclass

module aleaf;
  function automatic void af_bare(input int v);          // F01 / F02 / F06
    assert (v != 50);
  endfunction
endmodule

// ===========================================================================
// SECTION 3 — $assertcontrol identity (define-selected, +define+CTLnn).
// ===========================================================================

module ctl_leaf;
  function automatic void ctl_c(input int v);
    assert (v != 3);
  endfunction
  function automatic void ctl_cl(input int v);
    mylbl: assert (v != 3);
  endfunction
  // CTL08: the control call is issued from inside the callee itself.  The
  // scope it names is the CTL08 instance, so this function is only ever called
  // on c08k0.
  function automatic void ctl_coff(input int v);
    $assertoff(0, top.c08k0);
    assert (v != 3);
  endfunction
endmodule

// ===========================================================================
// SECTION 4 — fork-after-deferred (define-selected, +define+FD_xxx).
// ===========================================================================

module fd_leaf;
  function automatic void fd_bare(input int v);
    assert (v != 3);
  endfunction
  function automatic void fd_deferred(input int v);
    assert #0 (v != 14);
  endfunction
endmodule

// ===========================================================================
// SECTION 6 — exotic callee shapes (leaf modules).  Unique leaf names
// (`ofn`, `xt`, `xf`, `xr`) so the inliner cannot bind these calls to any
// section 1/2 body.
// ===========================================================================

// X02: a callee with an OUTPUT formal.  try_inline_task_args admits Output
// ports, so the call is inlined from a compiled loop and the assertion loses
// its instance prefix on buggy xezim (`top.ofn` instead of `top.x02i.ofn`).
// The trailing `o = v` also proves the output formal still writes back.
module xleaf_o;
  function automatic void ofn(input int v, output int o);
    assert (v != 42);
    o = v;
  endfunction
endmodule

// X03 (regression guard, correct today): a TASK callee from a compiled loop.
module xleaf_t;
  task automatic xt(input int v);
    assert (v != 43);
  endtask
endmodule

// X04 (regression guard, correct today): a non-void callee used in
// EXPRESSION position (`x04_q = x04i.xf(44)`); 2-segment calls in expression
// position never take the inline path.
module xleaf_e;
  function automatic int xf(input int v);
    assert (v != 44);
    return v;
  endfunction
endmodule

// X05 (regression guard, correct today): the callee reads its OWN module's
// variable (xr_cnt == 0, so the assertion fails); the scope stays with the
// callee instance.
module xleaf_r;
  int xr_cnt;
  function automatic void xr(input int v);
    assert (xr_cnt == 3);
  endfunction
endmodule

// ===========================================================================
// SECTION 7 — bind-scope callees and inliner-boundary shapes.  Unique leaf
// names (`bf`, `bfo`, `bh_f`, `bh_p`, `bf2`, `rp`, `rr`, `rd`, `sf2`, `rp2`)
// so the inliner cannot bind these calls to any earlier body.
// ===========================================================================

// B1/B2: a plain leaf that is only ever instantiated via `bind top ...` —
// its callees are reached through the bound instance `xbi` (2-segment call).
module xleaf_bind;
  function automatic void bf(input int v);                 // B1
    assert (v != 60);
  endfunction
  function automatic void bfo(input int v, output int o);  // B2
    assert (v != 61);
    o = v;
  endfunction
endmodule

// B3 (guard) + B5: a bound module with its own compiled loop (1-segment
// call, correctly scoped on both tools) and its own clocked always whose
// predicate writes bh_n — the #1954 shape inside a bound scope.
module xleaf_bindhost;
  function automatic void bh_f(input int v);               // B3 guard
    assert (v != 62);
  endfunction
  int bh_clk;
  int bh_n;
  function automatic bit bh_p(input int v);                // B5
    bh_n++;
    return 1;
  endfunction
  always @(posedge bh_clk) assert (bh_p(1));
  initial begin
    for (int i = 0; i < 4; i++) if (i == 3) bh_f(62);
  end
  initial begin
    #90 bh_clk = 0;
    #1 bh_clk = 1;
    #1 bh_clk = 0;
    #1 bh_clk = 1;
    #1 bh_clk = 0;
  end
endmodule

// B4: bound into xmid7 (instantiated as top.m7), so the call from top is
// 3-segment (`m7.bi2.bf2`).
module xleaf_bind2;
  function automatic void bf2(input int v);
    assert (v != 63);
  endfunction
endmodule

module xmid7;
endmodule

// I6/I7/I9/I10/I11/I13: inliner-boundary callees.  `rp` is called from a
// foreach (I6, guard) and from a bare repeat with no begin/end (I7, red);
// `rr` returns before its assert (I9, guard); `rd` has a default formal
// (I10, guard); `sf2` is static (I11, red); `rp2` is only called from a
// task that itself contains a loop (I13, guard).
module xleaf_s;
  function automatic void rp(input int v);
    assert (v != 64);
  endfunction
  function automatic void rr(input int v);
    if (v == 1) return;
    assert (v == 81);           // fails only if the early return is ignored
  endfunction
  function automatic void rd(input int v = 82);
    assert (v != 82);
  endfunction
  function void sf2(input int v);                          // static storage
    assert (v != 65);
  endfunction
  function automatic void rp2(input int v);
    assert (v != 66);
  endfunction
endmodule

// ===========================================================================
// The single root module.  All scenarios share it so the design keeps exactly
// one elaborated root (required for the defect to reproduce).
// ===========================================================================

module top;
  import cpkg::*;

  leaf     i0();
  leaf     i1();
  mid      m0();
  genhost  gh();
  genif    gi();
  gencase  gc();
  ifc      if0();
  aleaf    ai0();
  aifc     aif0();

  // Section 3 — one instance pair per $assertcontrol scenario, so each
  // scenario's $assertoff/$assertkill names only its own instances.
  ctl_leaf c01k0(); ctl_leaf c01k1();
  ctl_leaf c02k0(); ctl_leaf c02k1();
  ctl_leaf c03k0(); ctl_leaf c03k1();
  ctl_leaf c04k0(); ctl_leaf c04k1();
  ctl_leaf c05k0(); ctl_leaf c05k1();
  ctl_leaf c06k0(); ctl_leaf c06k1();
  ctl_leaf c07k0(); ctl_leaf c07k1();
  ctl_leaf c08k0(); ctl_leaf c08k1();

  // Section 4 — one instance per fork-after-deferred variant.
  fd_leaf  fd_nothing();
  fd_leaf  fd_display();
  fd_leaf  fd_call();
  fd_leaf  fd_begin();
  fd_leaf  fd_fork();
  fd_leaf  fd_empty();
  fd_leaf  fd_jany();    // FD_JANY: join_any wake drops the deferred report
  fd_leaf  fd_jnone();   // FD_JNONE: guard — join_none keeps it

  // Section 6 — one instance per exotic callee shape.
  xleaf_o  x02i();
  xleaf_t  x03i();
  xleaf_e  x04i();
  xleaf_r  x05i();

  // Section 7 — inliner-boundary leaf, host for the 3-segment bind call,
  // and the CTL09 $assertoff-levels instance.
  xleaf_s  xs_i();
  xmid7    m7();
  ctl_leaf c09k0();

  int s;
  int aclk;
  int as;
  int aen;
  int edge_count;   // F-group clock edges, checked by run.bash

  // ======================================================================
  // SECTION 5 (design half) — #1954/#1955 predicate semantics.
  // ======================================================================
  int de_n;         // DE1: calls of de_f() (one per clock edge expected)
  int de_clk;       // DE1/DE2 clock (two edges, driven at #80)
  int de_edges;     // sanity: edges actually applied
  de_cls de_o = new;   // DE2: class-method predicate object
  wo_cls wo_o  = new;  // WO1: writing-predicate object (assertions off)
  wo_cls wo_o2 = new;  // WO2: control object (assertions on)
  int de_n3;        // DE3: always_ff-flavor counter (one per edge expected)
  int an;           // DE5: assume-flavor counter (one per edge expected)
  int wo3_n;        // WO3 guard: module-var post-inc predicate, must stay 0
  int wo4_n;        // WO4 guard: pre-inc predicate, must stay 0
  int wo5_n;        // WO5 guard: write inside a call argument, must stay 0

  // SECTION 7 design half.
  int de_n5;        // DE7: nested-if flavor counter (one per edge expected)
  int fe_n;         // DE8: failing-predicate flavor counter (ditto)
  int dd_n;         // DE9: deferred flavor counter (ditto)
  bit de_gate;      // DE7: gate in front of the assert
  int lv_clk;       // CTL09: clock for the top-direct levels-target assert
  int lv_n;         // CTL09: must stay 0 (silenced by $assertoff(1, top))
  int xbi_q;        // B2: output formal write-back target through bind
  int xarr[4];      // I6: foreach array
  wo_kcls wo_k = new;  // WO6: writing-predicate assume object (kill window)

  // DE1 (#1954, the issue's own shape): the predicate calls a function that
  // both writes and displays, so a double evaluation is observable in de_n.
  function automatic bit de_f(input int v);
    de_n = de_n + 1;
    $display("de_f(%0d)", v);
    return 1;
  endfunction

  always @(posedge de_clk) assert (de_f(de_n));    // DE1
  always @(posedge de_clk) assert (de_o.tick());   // DE2 (cousin: method call)

  // DE3 (#1954, always_ff flavor) and DE5 (#1954, assume flavor): the same
  // double-evaluation reproduces through the always_ff lowering and through
  // `assume` (which shares the Assertion arm).  DE4 is intentionally absent:
  // a task cannot appear in expression position.
  function automatic bit de_f3(input int v);
    de_n3 = de_n3 + 1;
    return 1;
  endfunction
  function automatic bit as_f(input int v);
    an = an + 1;
    return 1;
  endfunction
  function automatic bit wo5_f(input int v);
    return 1;
  endfunction

  always_ff @(posedge de_clk) assert (de_f3(de_n3));  // DE3
  always @(posedge de_clk) assume (as_f(an));         // DE5

  // DE7 (#1954, nested-if flavor), DE8 (#1954, failing-predicate flavor)
  // and DE9 (guard, deferred flavor): the same two de_clk edges drive all
  // three.  DE8's predicate returns 0, so it also proves a FAILING
  // predicate's side effect doubles while its report still prints once;
  // DE9's deferred assert must run its predicate exactly once.
  function automatic bit de_f5(input int v);
    de_n5 = de_n5 + 1;
    return 1;
  endfunction
  function automatic bit fe_f(input int v);
    fe_n = fe_n + 1;
    return 0;
  endfunction
  function automatic bit dd_f(input int v);
    dd_n = dd_n + 1;
    return 0;
  endfunction
  always @(posedge de_clk) if (de_gate) assert (de_f5(de_n5));  // DE7
  always @(posedge de_clk) assert (fe_f(fe_n));                 // DE8
  always @(posedge de_clk) assert #0 (dd_f(dd_n));              // DE9
  initial de_gate = 1;

  // CTL09: a top-direct clocked assert — the levels target.  Its clock
  // only ticks inside the CTL09 window while $assertoff(1, top) is active.
  always @(posedge lv_clk) assert (lv_n++ >= 0);
  initial lv_clk = 0;

  // I13: a task whose own body contains the loop, enabled from a compiled
  // loop — the double nesting keeps the callee correctly scoped.
  task automatic xtk(input int v);
    for (int i = 0; i < 4; i++) if (i == 3) xs_i.rp2(v);
  endtask

  // ======================================================================
  // SECTION 6 (design half) — X06: a generate-block callee in the caller's
  // OWN module (2-segment call `xgb.gxf`), correct on both tools today.
  // ======================================================================
  if (1) begin : xgb
    function automatic void gxf(input int v);
      assert (v != 46);
    endfunction
  end

  int x02_q;        // X02: output formal write-back target
  int x04_q;        // X04: expression-position call result

  // A11: the call site is an always_comb.
  always_comb begin
    if (s == 20) i0.f_bare(s);
  end

  // F01/F03/F04/F05/F06: one always_ff, selected by `as`.
  always_ff @(posedge aclk) begin
    if (as == 50) ai0.af_bare(as);                   // F01
    if (as == 51) apkg::apkg_fn(as);                 // F03
    if (as == 52) aif0.aif_c(as);                    // F05
    if (as == 53) begin                              // F04
      acls o;
      o = new;
      o.acls_m(as);
    end
    for (int i = 0; i < 4; i++)                      // F06
      if (as == 54 && i == 3) ai0.af_bare(50);
  end

  // F02: always_latch.
  always_latch begin
    if (aen) ai0.af_bare(as);                        // F02
  end

  // K23/K24/K25 (cousin controls): a subroutine that itself contains a for
  // loop.  The outer loop cannot inline it, so the scope is already right.
  task automatic t_caller(input int v);
    for (int i = 0; i < 4; i++) if (i == 3) i0.f_bare(v);
  endtask

  function automatic void fn_caller(input int v);
    for (int i = 0; i < 4; i++) if (i == 3) i0.f_bare(v);
  endfunction

  class C;
    function void C_m(input int v);
      for (int i = 0; i < 4; i++) if (i == 3) i0.f_bare(v);
    endfunction
  endclass

  // ======================================================================
  // A group — call sites that are themselves compiled to bytecode.
  // ======================================================================
  initial begin
    for (int i = 0; i < 4; i++) if (i == 3)  i0.f_bare(i);      // A01
    for (int i = 0; i < 5; i++) if (i == 4)  i0.f_assume(i);    // A02
    for (int i = 0; i < 6; i++) if (i == 5)  i0.f_lbl(i);       // A03
    for (int i = 0; i < 7; i++) if (i == 6)  i0.f_blk(i);       // A04
    for (int i = 0; i < 8; i++) if (i == 7)  i0.f_blklbl(i);    // A05
    for (int i = 0; i < 10; i++) begin                           // A06
      if (i == 8) i0.f_two(i);
      if (i == 9) i0.f_two(i);
    end
    for (int i = 0; i < 11; i++) if (i == 10) i0.f_if(i);       // A07
    for (int i = 0; i < 12; i++) if (i == 11) i0.f_outer(i);    // A08
    for (int i = 0; i < 13; i++) if (i == 12) i0.f_shared(i);   // A09a
    for (int i = 0; i < 13; i++) if (i == 12) i1.f_shared(i);   // A09b
    for (int i = 0; i < 4; i++)  if (i == 3)  m0.deep.f_bare(i);// A10
    s = 20;                                                     // A11
    for (int i = 0; i < 19; i++)                                // A12
      if (i == 18)
        case (i)
          18:   i0.f_bare(3);
          default: ;
        endcase
    for (int i = 0; i < 2; i++)                                 // A13
      for (int j = 0; j < 4; j++)
        if (j == 3) i0.f_bare(j);
    for (int i = 0; i < 22; i++) if (i == 21) cpkg::pkg_fn(i);  // A14
    for (int i = 0; i < 22; i++) if (i == 21) pkg_fn(i);        // A15
    for (int i = 0; i < 32; i++) if (i == 31) begin             // A16
      cls o;
      o = new;
      o.m(i);
    end
    for (int i = 0; i < 31; i++) if (i == 30) if0.c(i);         // A17
    while (1) begin                                             // A18
      i0.f_bare(3);
      break;
    end
    for (int i = 0; i < 23; i++) if (i == 22) cpkg::pkg_outer(i);// A19
  end

  // ======================================================================
  // K group — the SAME callees from plain statements / non-compiled sites.
  // ======================================================================
  initial begin
    i0.f_bare(3);                                               // K01
    i0.f_assume(4);                                             // K02
    i0.f_lbl(5);                                                // K03
    i0.f_blk(6);                                                // K04
    i0.f_blklbl(7);                                             // K05
    i0.f_two(8);                                                // K06a
    i0.f_two(9);                                                // K06b
    i0.f_if(10);                                                // K07
    i0.f_outer(11);                                             // K08
    i0.f_shared(12);                                            // K09a
    i1.f_shared(12);                                            // K09b
    m0.deep.f_bare(3);                                          // K10
    i0.k_task(13);                                              // K11
    i0.k_deferred(14);                                          // K12
    i0.k_final(15);                                             // K13
    i0.k_error(16);                                             // K14
    i0.k_percentm(17);                                          // K15
    i0.k_cover(18);                                             // K16 (silent)
    gh.gb[0].gh_c(19);                                          // K17
    begin
      int j;
      j = 0;
      repeat (1) begin                                          // K19
        i0.f_bare(3);
      end
    end
    begin
      int j;
      j = 0;
      while (j < 1) begin                                       // K20
        i0.f_bare(3);
        j = j + 1;
      end
    end
    begin
      int j;
      j = 0;
      do begin                                                  // K26
        i0.f_bare(3);
        j = j + 1;
      end while (j < 1);
    end
    t_caller(3);                                                // K23
    fn_caller(3);                                               // K24
    begin
      C o;
      o = new;
      o.C_m(3);                                                 // K25
    end
    gi.gif.gi_c(23);                                            // K27
    gc.gcs.gc_c(24);                                            // K28
  end

  // K21: the fork must live in its own process.
  initial begin
    fork
      i0.f_bare(3);
    join
  end

  // F-group stimulus: one clock edge per scenario, then the latch enable.
  initial begin
    as = 50; aclk = 0; #1; aclk = 1; edge_count++; #1;
    as = 51; aclk = 0; #1; aclk = 1; edge_count++; #1;
    as = 52; aclk = 0; #1; aclk = 1; edge_count++; #1;
    as = 53; aclk = 0; #1; aclk = 1; edge_count++; #1;
    as = 54; aclk = 0; #1; aclk = 1; edge_count++; #1;
    as = 55; aclk = 0; #1; aclk = 1; edge_count++; #1;
    as = 50; #1; aen = 1;
  end
  // ======================================================================
  // SECTION 3 — $assertcontrol identity.  One scenario per instance pair,
  // each in its own time window so the control calls cannot interfere.
  // ======================================================================
  initial begin #30;                                   // CTL01
    $assertoff(0, top.c01k0);
    for (int i = 0; i < 4; i++) c01k0.ctl_c(i);
    for (int i = 0; i < 4; i++) c01k1.ctl_c(i);
  end

  initial begin #31;                                   // CTL02
    $assertoff(0, top.c02k0.ctl_c);
    for (int i = 0; i < 4; i++) c02k0.ctl_c(i);
    for (int i = 0; i < 4; i++) c02k1.ctl_c(i);
  end

  initial begin #32;                                   // CTL03
    $assertkill(0, top.c03k0);
    for (int i = 0; i < 4; i++) c03k0.ctl_c(i);
    for (int i = 0; i < 4; i++) c03k1.ctl_c(i);
  end

  initial begin #33;                                   // CTL04
    $assertoff(0);
    $asserton(0, top.c04k1);
    for (int i = 0; i < 4; i++) c04k0.ctl_c(i);
    for (int i = 0; i < 4; i++) c04k1.ctl_c(i);
    $asserton(0);                                      // restore for later sections
  end

  initial begin #34;                                   // CTL05
    $assertoff(0);
    for (int i = 0; i < 4; i++) c05k0.ctl_c(i);
    for (int i = 0; i < 4; i++) c05k1.ctl_c(i);
    $asserton(0);                                      // restore for later sections
  end

  initial begin #35;                                   // CTL06
    $assertoff(0, top.c06k0.ctl_cl.mylbl);
    for (int i = 0; i < 4; i++) c06k0.ctl_cl(i);
    for (int i = 0; i < 4; i++) c06k1.ctl_cl(i);
  end

  initial begin #36;                                   // CTL07
    for (int i = 0; i < 2; i++) c07k0.ctl_c(3);
    $assertoff(0, top.c07k0);
    for (int i = 0; i < 2; i++) c07k0.ctl_c(3);
  end

  initial begin #37;                                   // CTL08
    for (int i = 0; i < 4; i++) c08k0.ctl_coff(3);
    for (int i = 0; i < 4; i++) c08k1.ctl_c(3);
  end

  initial begin #38;                                   // CTL09 (guard)
    $assertoff(1, top);      // level 1: silence top-direct assertions only
    for (int i = 0; i < 4; i++) c09k0.ctl_c(i);  // sub-instance: must report
    #1 lv_clk = 1;           // top-direct assert: must stay silenced
    #1 lv_clk = 0;
    $asserton(0, top);       // restore for later sections
  end

  // ======================================================================
  // SECTION 4 — fork-after-deferred.  One variant per instance, each in its
  // own time window.
  // ======================================================================
  initial begin #60; fd_nothing.fd_deferred(14); end   // FD_NOTHING

  initial begin #61;                                   // FD_DISPLAY
    fd_display.fd_deferred(14);
    $display("after-display");
  end

  initial begin #62;                                   // FD_CALL
    fd_call.fd_deferred(14);
    fd_call.fd_bare(3);
  end

  initial begin #63;                                   // FD_BEGIN
    fd_begin.fd_deferred(14);
    begin
      fd_begin.fd_bare(3);
    end
  end

  initial begin #64;                                   // FD_FORK
    fd_fork.fd_deferred(14);
    fork
      fd_fork.fd_bare(3);
    join
  end

  initial begin #65;                                   // FD_EMPTY
    fd_empty.fd_deferred(14);
    fork
      $display("after-fork-empty");
    join
  end

  initial begin #66;                                   // FD_JANY
    fd_jany.fd_deferred(14);
    fork
      fd_jany.fd_bare(3);
      begin #1; fd_jany.fd_bare(3); end
    join_any
    #2;                                                // let the late child finish
  end

  initial begin #67;                                   // FD_JNONE (guard)
    fd_jnone.fd_deferred(14);
    fork
      fd_jnone.fd_bare(3);
    join_none
    #2;                                                // let the child run
  end

  // ======================================================================
  // SECTION 5 stimulus — predicate semantics (#1954/#1955).  WO1 owns the
  // quiet window #70 (nothing else fires there) because its $assertoff is
  // global; the restore follows the CTL04/05 pattern.  The DE clock runs at
  // #80+, after the restore, so DE1/DE2 assertions are evaluated while on.
  // ======================================================================
  initial begin #70;                                   // WO1 (#1955) + WO2
    $assertoff(0);
    repeat (500) wo_o.m();
    $asserton(0);                                      // restore for later
    repeat (10) wo_o2.m();                             // WO2 control (on)
  end

  // WO3/WO4/WO5 pin the bug boundary: an assert written DIRECTLY in a
  // sequential (initial-loop) context must not evaluate its predicate while
  // off — the #1955 mis-evaluation is specific to the inlined-callee shape.
  // All three counters must stay 0 on a correct tool (and do so on xezim
  // today, so these are regression guards, not reds).
  initial begin #71;                                   // WO3/WO4/WO5 guards
    $assertoff(0);
    repeat (100) begin assert (wo3_n++ >= 0); end      // WO3: module-var post-inc
    repeat (100) begin assert (++wo4_n >= 0); end      // WO4: pre-inc form
    repeat (100) begin assert (wo5_f(wo5_n++)); end    // WO5: write in argument
    $asserton(0);
  end

  // WO6 (#1955 kill cousin): the same writing-predicate callee shape, but
  // silenced with $assertkill instead of $assertoff.  S20.12 kill must also
  // stop the predicate from being evaluated, so wo_k.count must stay 0.
  // Own quiet window (#72); the restore follows the CTL04/05 pattern.
  initial begin #72;                                   // WO6
    $assertkill(0);
    repeat (100) wo_k.am();
    $asserton(0);
  end

  initial begin #80;                                   // DE1/DE2: two edges
    de_clk = 0;
    #1 de_clk = 1; de_edges++;
    #1 de_clk = 0;
    #1 de_clk = 1; de_edges++;
    #1 de_clk = 0;
  end

  // ======================================================================
  // SECTION 6 stimulus — exotic callee shapes, each failing exactly once.
  // ======================================================================
  initial begin
    for (int i = 0; i < 4; i++) if (i == 3) ufn(41);              // X01a compiled loop
    for (int i = 0; i < 4; i++) if (i == 3) x02i.ofn(42, x02_q);  // X02 output formal
    for (int i = 0; i < 4; i++) if (i == 3) x03i.xt(43);          // X03 task callee
    for (int i = 0; i < 4; i++) if (i == 3) x04_q = x04i.xf(44);  // X04 expr position
    for (int i = 0; i < 4; i++) if (i == 3) x05i.xr(45);          // X05 callee-owned read
    for (int i = 0; i < 4; i++) if (i == 3) xgb.gxf(46);          // X06 generate callee
    for (int i = 0; i < 4; i++) if (i == 3) utn(47);              // X07 $unit task
    S::sf(48);                                                    // X08 static method
  end

  initial begin
    fork
      ufn(41);                                                    // X01b fork body
    join
  end

  // ======================================================================
  // SECTION 7 stimulus — bind callees + inliner-boundary call sites, each
  // failing exactly once, in the quiet window after the DE clock (#85).
  // ======================================================================
  initial begin #85;
    for (int i = 0; i < 4; i++) if (i == 3) xbi.bf(60);          // B1 bind 2-seg
    for (int i = 0; i < 4; i++) if (i == 3) xbi.bfo(61, xbi_q);  // B2 bind output
    for (int i = 0; i < 4; i++) if (i == 3) m7.bi2.bf2(63);      // B4 bind 3-seg
    foreach (xarr[i]) if (i == 3) xs_i.rp(64);                   // I6 foreach guard
    repeat (1) xs_i.rp(64);                                      // I7 bare repeat
    for (int i = 0; i < 4; i++) if (i == 3) xs_i.rr(1);          // I9 return guard
    for (int i = 0; i < 4; i++) if (i == 3) xs_i.rd();           // I10 default guard
    for (int i = 0; i < 4; i++) if (i == 3) xs_i.sf2(65);        // I11 static callee
    for (int j = 0; j < 4; j++) if (j == 3) xtk(66);             // I13 task-in-loop
  end

  // ======================================================================
  // K22: a final-block caller — the one report emitted after $finish
  // starts.  Checked by run.bash (part of the 14 under top.i0.f_bare).
  // ======================================================================
  final begin
    for (int i = 0; i < 4; i++) if (i == 3) i0.f_bare(i);
  end

  // ======================================================================
  // Observable state.  Everything the old in-process checker read directly
  // is printed here as STIM / STATE marker lines at #100, after every
  // section has settled and before $finish.  run.bash greps these lines
  // out of the captured log; the SV side never parses its own output.
  // ======================================================================
  initial begin
    #100;
    $display("STIM s=%0d edge_count=%0d as=%0d aen=%0d", s, edge_count, as, aen);
    $display("STATE de_edges=%0d",   de_edges);
    $display("STATE de_n=%0d",       de_n);
    $display("STATE de_o_count=%0d", de_o.count);
    $display("STATE de_n3=%0d",      de_n3);
    $display("STATE an=%0d",         an);
    $display("STATE de_n5=%0d",      de_n5);
    $display("STATE fe_n=%0d",       fe_n);
    $display("STATE dd_n=%0d",       dd_n);
    $display("STATE wo_o_count=%0d",  wo_o.count);
    $display("STATE wo_o2_count=%0d", wo_o2.count);
    $display("STATE wo3_n=%0d",      wo3_n);
    $display("STATE wo4_n=%0d",      wo4_n);
    $display("STATE wo5_n=%0d",      wo5_n);
    $display("STATE wo_k_count=%0d", wo_k.count);
    $display("STATE lv_n=%0d",       lv_n);
    $display("STATE x02_q=%0d",      x02_q);
    $display("STATE x04_q=%0d",      x04_q);
    $display("STATE xbi_q=%0d",      xbi_q);
    $display("STATE xbh_bh_n=%0d",   xbh.bh_n);
    $display("DONE");
    $finish;
  end
endmodule

// ===========================================================================
// SECTION 7 bind directives (elaboration time).  xbi / xbh are bound into
// the root itself; bi2 is bound into xmid7, which top instantiates as m7,
// so the B4 call path is 3 segments.  bind adds no new elaboration roots —
// the single-root constraint is preserved.
// ===========================================================================
bind top xleaf_bind     xbi();
bind top xleaf_bindhost xbh();
bind xmid7 xleaf_bind2  bi2();


