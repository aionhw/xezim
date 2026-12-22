//! §19.5/§19.6: the LRM syntax parenthesizes a covergroup `iff` guard
//! (`cross ca, cb iff (sof === 1);`), but real code omits the parentheses
//! and the reference simulator accepts it. The unparenthesized guard must
//! parse on a coverpoint, a bin, a cross and a cross bin — and be honored
//! in sampling, not merely parsed: while it is false nothing counts.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

fn assert_line(lines: &[String], want: &str) {
    assert!(
        lines.iter().any(|l| l == want),
        "expected `{want}`, got {lines:?}"
    );
}

/// A cross in a class, `iff sof === 1` with no parentheses: the sample
/// counts only once `sof` is 1.
#[test]
fn cross_iff_unparenthesized_in_class() {
    let l = run(r#"
class c;
  bit sof; bit [1:0] a; bit [1:0] b;
  covergroup cg;
    ca: coverpoint a;
    cb: coverpoint b;
    cx: cross ca, cb iff sof === 1;
  endgroup
  function new(); cg = new(); endfunction
endclass
module top;
  initial begin
    c h = new();
    h.sof = 0; h.a = 0; h.b = 0; h.cg.sample();
    $display("guard off cx=%0.2f", h.cg.cx.get_inst_coverage());
    h.sof = 1; h.cg.sample();
    $display("guard on cx=%0.2f", h.cg.cx.get_inst_coverage());
  end
endmodule
"#);
    assert_line(&l, "guard off cx=0.00");
    // One of the 4x4 automatic cross bins.
    assert_line(&l, "guard on cx=6.25");
}

/// Coverpoint and bin guards without parentheses, the coverpoint's
/// followed by its bins body; both guards gate their counts.
#[test]
fn coverpoint_and_bin_iff_unparenthesized() {
    let l = run(r#"
module top;
  bit sof; bit [1:0] a; bit [1:0] b;
  covergroup cg;
    ca: coverpoint a iff sof === 1 { bins lo = {0}; bins hi = {1}; }
    cb: coverpoint b { bins lo = {0} iff sof === 1; bins hi = {1}; }
  endgroup
  cg c = new();
  initial begin
    sof = 0; a = 0; b = 0; c.sample();
    $display("guard off ca=%0.2f cb=%0.2f",
             c.ca.get_inst_coverage(), c.cb.get_inst_coverage());
    sof = 1; c.sample();
    $display("guard on ca=%0.2f cb=%0.2f",
             c.ca.get_inst_coverage(), c.cb.get_inst_coverage());
  end
endmodule
"#);
    assert_line(&l, "guard off ca=0.00 cb=0.00");
    assert_line(&l, "guard on ca=50.00 cb=50.00");
}

/// A cross bin's guard without parentheses, after a `binsof` select; and
/// the parenthesized forms still parse beside them.
#[test]
fn cross_bin_iff_unparenthesized() {
    let l = run(r#"
module top;
  bit sof; bit [1:0] a; bit [1:0] b;
  covergroup cg;
    ca: coverpoint a;
    cb: coverpoint b;
    cx: cross ca, cb iff (sof === 1) {
      bins sel = binsof(ca) intersect {0} iff sof === 1;
      bins rest = binsof(ca) intersect {[1:3]};
    }
  endgroup
  cg c = new();
  initial begin
    sof = 0; a = 0; b = 0; c.sample();
    $display("guard off cx=%0.2f", c.cx.get_inst_coverage());
    sof = 1; c.sample();
    $display("guard on cx=%0.2f", c.cx.get_inst_coverage());
  end
endmodule
"#);
    assert_line(&l, "guard off cx=0.00");
    // `sel` is one of the two user bins; `rest` was not sampled.
    assert_line(&l, "guard on cx=50.00");
}

/// Guard shapes that must not swallow what follows: an `inside` set
/// before the bins body, and a parenthesized operand of a comparison.
#[test]
fn iff_guard_expression_shapes() {
    let l = run(r#"
module top;
  bit [1:0] sof; bit [1:0] a; bit [1:0] b;
  covergroup cg;
    ca: coverpoint a iff sof inside {1, 2} { bins lo = {0}; bins hi = {1}; }
    cb: coverpoint b;
    cx: cross ca, cb iff (sof) === 1;
  endgroup
  cg c = new();
  initial begin
    sof = 0; a = 0; b = 0; c.sample();
    $display("guard off ca=%0.2f cx=%0.2f",
             c.ca.get_inst_coverage(), c.cx.get_inst_coverage());
    sof = 1; c.sample();
    $display("guard on ca=%0.2f cx=%0.2f",
             c.ca.get_inst_coverage(), c.cx.get_inst_coverage());
  end
endmodule
"#);
    assert_line(&l, "guard off ca=0.00 cx=0.00");
    assert_line(&l, "guard on ca=50.00 cx=12.50");
}

/// A ternary on either side of the guard (§19.5) and a cross tuple-list
/// bin's guard (§19.6.1.4): each guard gates its count instead of being
/// absorbed into the sampled expression.
#[test]
fn iff_guard_ternary_and_tuple_bin() {
    let l = run(r#"
module top;
  bit sof; bit [1:0] a; bit [1:0] b;
  covergroup cg;
    ca: coverpoint a iff sof ? 1'b1 : 1'b0;
    cb: coverpoint sof ? b : 2'd0 iff (sof === 1'b1);
    cc: coverpoint sof ? b : 2'd0 iff sof === 1'b1;
  endgroup
  covergroup cgx;
    ca: coverpoint a;
    cb: coverpoint b;
    cx: cross ca, cb { bins one = '{'{1,2}} iff sof === 1'b1; }
  endgroup
  cg c = new();
  cgx x = new();
  initial begin
    sof = 0; a = 1; b = 2; c.sample(); x.sample();
    $display("guard off ca=%0.2f cb=%0.2f cc=%0.2f cx=%0.2f",
             c.ca.get_inst_coverage(), c.cb.get_inst_coverage(),
             c.cc.get_inst_coverage(), x.cx.get_inst_coverage());
    sof = 1; c.sample(); x.sample();
    $display("guard on ca=%0.2f cb=%0.2f cc=%0.2f cx=%0.2f",
             c.ca.get_inst_coverage(), c.cb.get_inst_coverage(),
             c.cc.get_inst_coverage(), x.cx.get_inst_coverage());
  end
endmodule
"#);
    assert_line(&l, "guard off ca=0.00 cb=0.00 cc=0.00 cx=0.00");
    // ca/cb/cc: one of 4 automatic bins each; cx: one of 16 cross bins.
    assert_line(&l, "guard on ca=25.00 cb=25.00 cc=25.00 cx=6.25");
}

/// The bare and parenthesized spellings sample identically: same guard,
/// same stimulus, same hit counts at every step.
#[test]
fn iff_guard_bare_matches_parenthesized_sampling() {
    let l = run(r#"
module top;
  bit sof; bit [1:0] a;
  covergroup bare;
    ca: coverpoint a iff sof === 1 { bins lo = {0}; bins hi = {1}; }
  endgroup
  covergroup paren;
    ca: coverpoint a iff (sof === 1) { bins lo = {0}; bins hi = {1}; }
  endgroup
  bare b = new();
  paren p = new();
  initial begin
    sof = 0; a = 0; b.sample(); p.sample();
    $display("off bare=%0.2f paren=%0.2f",
             b.ca.get_inst_coverage(), p.ca.get_inst_coverage());
    sof = 1; b.sample(); p.sample();
    $display("on-lo bare=%0.2f paren=%0.2f",
             b.ca.get_inst_coverage(), p.ca.get_inst_coverage());
    a = 1; b.sample(); p.sample();
    $display("on-hi bare=%0.2f paren=%0.2f",
             b.ca.get_inst_coverage(), p.ca.get_inst_coverage());
  end
endmodule
"#);
    assert_line(&l, "off bare=0.00 paren=0.00");
    assert_line(&l, "on-lo bare=50.00 paren=50.00");
    assert_line(&l, "on-hi bare=100.00 paren=100.00");
}

/// §19.5: a guard built from the loosest operators — implication
/// (`sof -> a == 0`), `||` — is the guard, not part of the sampled
/// expression: while it is false nothing counts, while true the
/// coverpoint value counts.
#[test]
fn iff_guard_implication_and_or_sampling() {
    let l = run(r#"
module top;
  bit sof; bit [1:0] a;
  covergroup cg;
    ca: coverpoint a iff sof -> a == 0 { bins lo = {0}; bins hi = {1}; }
    cb: coverpoint a iff sof || a === 1 { bins lo = {0}; bins hi = {1}; }
  endgroup
  cg c = new();
  initial begin
    sof = 1; a = 1; c.sample();
    $display("impl-false ca=%0.2f cb=%0.2f",
             c.ca.get_inst_coverage(), c.cb.get_inst_coverage());
    sof = 0; a = 1; c.sample();
    $display("impl-true ca=%0.2f cb=%0.2f",
             c.ca.get_inst_coverage(), c.cb.get_inst_coverage());
    sof = 0; a = 0; c.sample();
    $display("or-false ca=%0.2f cb=%0.2f",
             c.ca.get_inst_coverage(), c.cb.get_inst_coverage());
  end
endmodule
"#);
    // ca guard false, cb guard true (sof) and a=1 hits hi.
    assert_line(&l, "impl-false ca=0.00 cb=50.00");
    // ca guard true (antecedent false), a=1 hits hi; cb already there.
    assert_line(&l, "impl-true ca=50.00 cb=50.00");
    // ca guard true, a=0 hits lo; cb guard false, lo stays unhit.
    assert_line(&l, "or-false ca=100.00 cb=50.00");
}

/// §19.5: the guard is honored on every bin kind, not just value bins —
/// transition, `default`, `wildcard`, `ignore_bins` and `illegal_bins`
/// bins count (or exclude, or error) only while their guard holds.
#[test]
fn iff_guard_all_bin_kinds_sampling() {
    let l = run(r#"
module top;
  bit sof; bit [1:0] a;
  covergroup cgtr;
    ca: coverpoint a { bins tr = (0 => 1) iff sof === 1; bins hi = {1}; }
  endgroup
  covergroup cgdef;
    ca: coverpoint a { bins lo = {0}; bins other = default iff sof === 1; }
  endgroup
  covergroup cgwild;
    ca: coverpoint a {
      wildcard bins wc = {2'b0?} iff sof === 1; bins hi = {1};
    }
  endgroup
  covergroup cgign;
    ca: coverpoint a {
      bins lo = {0}; bins hi = {1}; ignore_bins ig = {0} iff sof === 1;
    }
  endgroup
  covergroup cgillegal;
    ca: coverpoint a {
      bins lo = {0}; bins hi = {1}; illegal_bins il = {2} iff sof === 1;
    }
  endgroup
  cgtr tr = new(); cgdef df = new(); cgwild wc = new();
  cgign ig = new(); cgillegal il = new();
  initial begin
    sof = 0;
    a = 0; tr.sample(); df.sample(); wc.sample(); ig.sample(); il.sample();
    a = 1; tr.sample();
    a = 2; df.sample(); il.sample();
    $display("off tr=%0.2f df=%0.2f wc=%0.2f ig=%0.2f il=%0.2f",
             tr.ca.get_inst_coverage(), df.ca.get_inst_coverage(),
             wc.ca.get_inst_coverage(), ig.ca.get_inst_coverage(),
             il.ca.get_inst_coverage());
    sof = 1;
    a = 0; tr.sample(); wc.sample();
    a = 1; tr.sample(); wc.sample(); ig.sample();
    a = 2; df.sample(); il.sample();
    $display("on tr=%0.2f df=%0.2f wc=%0.2f ig=%0.2f il=%0.2f",
             tr.ca.get_inst_coverage(), df.ca.get_inst_coverage(),
             wc.ca.get_inst_coverage(), ig.ca.get_inst_coverage(),
             il.ca.get_inst_coverage());
  end
endmodule
"#);
    // Guard off: tr counts only hi, wc nothing, ig counts lo (the
    // guarded-off ignore bin excludes nothing), and no illegal-bin
    // error for a=2. `default` and `illegal_bins` are not counted bins
    // (§19.11.1), so df is lo alone (100) and il is lo of lo/hi (50);
    // their guards show in the error count below, not the percentage.
    assert_line(&l, "off tr=50.00 df=100.00 wc=0.00 ig=50.00 il=50.00");
    // Exactly one illegal-bin error: the guard-on a=2 sample, not the
    // guard-off one.
    assert_eq!(
        l.iter().filter(|x| x.contains("Illegal bin hit")).count(),
        1,
        "{l:?}"
    );
    // Guard on: every counted bin kind counts; il stays lo of lo/hi.
    assert_line(&l, "on tr=100.00 df=100.00 wc=100.00 ig=100.00 il=50.00");
}
