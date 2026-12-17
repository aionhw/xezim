//! IEEE 1800-2023 §6.6.7, §7.6, §23.3.3: a whole-array driver of an unpacked
//! array of a resolved nettype contributes one driver per element, and each
//! element resolves its own drivers. A child module's output port driven by
//! a copy of another unpacked array (`assign o = r;`) was kept whole on the
//! array's container key by the bulk-copy lowering, so every element of the
//! parent's net resolved with no driver (§6.7.3). Issue #1655 (reported by
//! ds54e); the expected lines are the reference simulator's.

fn check_output(source: &str, expected: &[&str]) {
    let sim = xezim::simulate(source, 10_000).expect("simulate resolved nettype array");
    let output: Vec<_> = sim.output.iter().map(|line| line.message.trim()).collect();
    assert_eq!(output, expected);
}

const PKG: &str = r#"`timescale 1ns/1ps
package p;
  function automatic real fold(input real d[]);
    fold = 10.0;
    foreach (d[i]) fold += d[i];
  endfunction
  nettype real N with fold;
  function automatic int ifold(input int d[]);
    ifold = 100;
    foreach (d[i]) ifold += d[i];
  endfunction
  nettype int NI with ifold;
endpackage
"#;

/// The issue's reproducer: a pattern driver in the child, one element.
#[test]
fn child_pattern_driver_through_output_port() {
    let source = format!(
        "{PKG}{}",
        r#"
module source import p::*; (output N o[1]);
  assign o = '{1.0};
endmodule
module top;
  import p::*;
  N a[1];
  source s(a);
  initial begin
    #1;
    if (a[0] == 11.0) $display("PASS a=%g", a[0]);
    else $display("FAIL a=%g (expected 11)", a[0]);
    $finish;
  end
endmodule
"#
    );
    check_output(&source, &["PASS a=11"]);
}

/// A copy of a variable array, of an array of the same nettype, and of an
/// integral array drives each element of the parent's net once.
#[test]
fn child_array_copy_drives_each_element() {
    let source = format!(
        "{PKG}{}",
        r#"
module src_var import p::*; (output N o[2]);
  real r[2] = '{3.0, 4.0};
  assign o = r;
endmodule
module src_net import p::*; (output N o[2]);
  N c[2];
  assign c = '{5.0, 6.0};
  assign o = c;
endmodule
module src_int import p::*; (output NI o[2]);
  int r[2] = '{7, 8};
  assign o = r;
endmodule
module top;
  import p::*;
  N a[2], b[2];
  NI ia[2];
  src_var sv(a);
  src_net sn(b);
  src_int si(ia);
  initial begin
    #1;
    $display("var %g %g", a[0], a[1]);
    $display("net %g %g", b[0], b[1]);
    $display("int %0d %0d", ia[0], ia[1]);
    $finish;
  end
endmodule
"#
    );
    check_output(&source, &["var 13 14", "net 25 26", "int 107 108"]);
}

/// A pattern driver of an array private to the child.
#[test]
fn child_private_array_pattern_driver() {
    let source = format!(
        "{PKG}{}",
        r#"
module child import p::*; ;
  N b[2];
  assign b = '{1.0, 2.0};
  NI ib[2];
  assign ib = '{5, 6};
  initial begin #1 $display("child %g %g int %0d %0d", b[0], b[1], ib[0], ib[1]); end
endmodule
module top;
  child ch();
  initial #2 $finish;
endmodule
"#
    );
    check_output(&source, &["child 11 12 int 105 106"]);
}

/// A WHOLE-ARRAY driver of a resolved nettype array in the TOP module: the
/// eager path kept `assign d = r;` whole on the container key while the
/// resolver keys are per element, so every element resolved empty (§6.7.3).
/// Split the whole driver per element (full copies, slices, and patterns) so
/// each element folds its own driver. Issue #1655; the expected lines are the
/// reference simulator's.
#[test]
fn top_whole_array_driver_splits_per_element() {
    let source = format!(
        "{PKG}{}",
        r#"
module top;
  import p::*;
  real rr[4] = '{1.0, 2.0, 3.0, 4.0};
  N whole[4];
  assign whole = rr;              // whole-array copy: fold each rr[i]
  N sl[2];
  assign sl = rr[1:2];            // slice driver: fold rr[1], rr[2]
  N pat[2];
  assign pat = '{5.0, 6.0};       // pattern driver: fold 5.0, fold 6.0
  N ok[1];
  assign ok[0] = 99.0;            // unrelated net must stay uncorrupted
  initial begin
    #1;
    $display("whole %g %g %g %g", whole[0], whole[1], whole[2], whole[3]);
    $display("sl %g %g", sl[0], sl[1]);
    $display("pat %g %g", pat[0], pat[1]);
    $display("ok %g", ok[0]);
    $finish;
  end
endmodule
"#
    );
    check_output(
        &source,
        &["whole 11 12 13 14", "sl 12 13", "pat 15 16", "ok 109"],
    );
}

/// A DELAYED driver of a resolved-nettype array element keeps its own delay
/// (§10.3.3) in front of the per-element resolution: `assign #2 a = '{2.5};`
/// stages that contribution onto its own `a[0]$drv0` signal (behind its own
/// delay) and the element re-resolves the moment it fires, so 13.5 shows at 3
/// ns, not 11. A VARIABLE delay `#(dv)` routes through the same stage with the
/// runtime delay expression instead of the one-tick placeholder. Issue #1655;
/// the expected lines are the reference simulator's.
#[test]
fn delayed_driver_of_an_element_stages_own_delay() {
    let source = format!(
        "{PKG}{}",
        r#"
module top;
  import p::*;
  N ca[1];
  assign ca = '{1.0};
  assign #2 ca = '{2.5};          // constant delayed driver (2 ns)
  N va[1];
  int dv = 2;
  assign va = '{1.0};
  assign #(dv) va = '{2.5};       // variable delayed driver (#(dv))
  initial begin
    #1 $display("cR1 %g vR1 %g", ca[0], va[0]);
    #2 $display("cR3 %g vR3 %g", ca[0], va[0]);
    $finish;
  end
endmodule
"#
    );
    check_output(&source, &["cR1 11 vR1 11", "cR3 13.5 vR3 13.5"]);
}

/// A pattern driver of a PACKED-STRUCT nettype array element: the element type
/// is the nettype NAME (`NP`), which the whole-array pattern expansion must
/// resolve to its data type (the packed struct `P`) so the inner pattern
/// `'{a: 2, b: 3}` is evaluated typed (no "uncovered member" warning) and each
/// driver folds its members. Issue #1655; the expected lines are the reference
/// simulator's.
#[test]
fn packed_struct_nettype_element_pattern() {
    let pkg = r#"`timescale 1ns/1ps
package p;
  typedef struct packed { int a; int b; } P;
  function automatic P pfold(input P d[]);
    P r;
    r.a = 0;
    r.b = 0;
    foreach (d[i]) begin r.a += d[i].a; r.b += d[i].b; end
    return r;
  endfunction
  nettype P NP with pfold;
endpackage
"#;
    let source = format!(
        "{pkg}{}",
        r#"
module top;
  import p::*;
  NP pb[1];
  assign pb = '{'{a: 2, b: 3}};
  assign pb = '{'{a: 1, b: 1}};   // two drivers fold member-wise
  initial begin
    #1 $display("%0d %0d", pb[0].a, pb[0].b);
    $finish;
  end
endmodule
"#
    );
    check_output(&source, &["3 4"]);
}

/// A DELAYED whole-array driver in a CHILD module reaching the array through an
/// output PORT (the lazy pending-materialization path): `assign #2 o = '{2.5};`
/// on `output N o[1]` must keep its own delay and re-resolve `a[0]` (merged via
/// the port) when it fires, so 13.5 shows at 3 ns, not 11. Issue #1655; the
/// expected lines are the reference simulator's.
#[test]
fn child_delayed_driver_reaches_port_merged_element() {
    let source = format!(
        "{PKG}{}",
        r#"
module child import p::*; (output N o[1]);
  assign o = '{1.0};
  assign #2 o = '{2.5};          // delayed whole-array driver on the lazy path
endmodule
module top;
  import p::*;
  N a[1];
  child c(a);
  initial begin
    #1 $display("R1 %g", a[0]);
    #2 $display("R3 %g", a[0]);
    $finish;
  end
endmodule
"#
    );
    check_output(&source, &["R1 11", "R3 13.5"]);
}
