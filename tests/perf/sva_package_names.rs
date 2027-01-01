//! §26.3: a constant or an enumeration label in a boolean of a concurrent
//! assertion (§16.7) is the one of the package that the module imports, or
//! that `pkg::NAME` names, when another package that is in use declares the
//! name too. The compiled boolean dropped the package (`sva_leaf_name`), and
//! its first runs alone are checked against the interpreter. In each design
//! the values that tell the packages apart come only after those runs. A
//! module's own label or constant of the same name stays its own (§23.9), and
//! a name that one package has stays compiled.

use super::sva_leaf_code::{
    MODES, assert_evals_add_up, assert_no_divergence, counter, design_dir, refused, run_in, t_lines,
};

/// Every form in three modules: one that imports `pa`, one that imports `pb`
/// and writes `pa::` names too, and one with its own label and constant.
/// `v` counts from 0, so each assertion must fire at one value: its number
/// is what the row prints, and `n` how often the assertion fired.
const FORMS: &str = r#"
`timescale 1ps/1ps
package pa;
  typedef enum logic [6:0] {ZERO = 7'd0, INIT = 7'd20} en_t;
  localparam logic [6:0] L = 7'd30;
  localparam int K = 40;
  localparam logic signed [7:0] S = -8'sd50;
  localparam logic [99:0] W = {1'b1, 92'd0, 7'd60};
  logic [6:0] q = 7'd70;
endpackage
package pb;
  typedef enum logic [6:0] {ZERO = 7'd0, INIT = 7'd21} en_t;
  localparam logic [6:0] L = 7'd31;
  localparam int K = 41;
  localparam logic signed [7:0] S = -8'sd51;
  localparam logic [99:0] W = {1'b1, 92'd0, 7'd61};
  logic [6:0] q = 7'd71;
endpackage

`define FORM(i, name, e) \
  int n``i = 0, at``i = -1; \
  a``i: assert property (@(posedge clk) (e) |-> 1'b0) else begin n``i++; at``i = $sampled(v); end \
  final $display("T %s %s at %0d times %0d", WHO, name, at``i, n``i);

`define FORMS(P) \
  `FORM(0, "==", v == P INIT) \
  `FORM(1, "!=", !(v != P INIT)) \
  `FORM(2, "===", v === P L) \
  `FORM(3, "inside", v inside {P INIT}) \
  `FORM(4, "inside range", v inside {[P L:P L]}) \
  `FORM(5, "order", v >= P K && v <= P K) \
  `FORM(6, "minus", (v - P INIT) == 0) \
  `FORM(7, "int", v == P K) \
  `FORM(8, "signed", $signed({1'b0, v}) == -P S) \
  `FORM(9, "wide", {1'b1, 92'd0, v} == P W) \
  `FORM(10, "?:", v[0] ? v == P L : v == P L) \
  `FORM(11, "concatenation", {v, P ZERO} == {P L, 7'd0}) \
  `FORM(12, "xor", ~|(v ^ P INIT)) \
  `FORM(13, "$past", $past(v) == P INIT) \
  `FORM(14, "$isunknown", !$isunknown(P L) && v == P L)

module in_a import pa::*; (input logic clk, input logic [6:0] v);
  localparam string WHO = "a";
  `FORMS()
endmodule
module in_b import pb::*; (input logic clk, input logic [6:0] v);
  localparam string WHO = "b";
  `FORMS()
endmodule
module in_c import pb::*; (input logic clk, input logic [6:0] v);
  localparam string WHO = "pa::";
  `FORMS(pa::)
  // The other places of a name in an assertion: the clock's guard, the
  // abort condition, a sequence, a named property and a package's variable.
  `FORM(20, "own import", v == INIT)
  `FORM(21, "variable", v == pa::q)
  int g = 0, d = 0, s = 0, p = 0;
  a_g: assert property (@(posedge clk iff v == pa::INIT) v != 7'd20) else g++;
  a_d: assert property (@(posedge clk) disable iff (v != pa::INIT) v != 7'd20) else d++;
  a_s: assert property (@(posedge clk) v == pa::INIT ##1 v == pa::INIT + 1 |-> 1'b0) else s++;
  property is_l(x); @(posedge clk) x == pa::L |-> 1'b0; endproperty
  a_p: assert property (is_l(v)) else p++;
  final $display("T guard %0d disable %0d sequence %0d property %0d", g, d, s, p);
endmodule
module own (input logic clk, input logic [6:0] v);
  localparam string WHO = "own";
  typedef enum logic [6:0] {ZERO = 7'd0, INIT = 7'd22} en_t;
  localparam logic [6:0] L = 7'd32;
  `FORM(0, "==", v == INIT)
  `FORM(1, "===", v === L)
endmodule

module top;
  logic clk = 0;
  logic [6:0] v = 0;
  in_a a (.*);
  in_b b (.*);
  in_c c (.*);
  own o (.*);
  always #5 clk = ~clk;
  always @(negedge clk) v <= v + 1;
  initial begin #1200; $finish; end
endmodule
"#;

/// The value at which each form fires, for a package whose constants are
/// `d` more than those of `pa`.
fn forms(who: &str, d: u32) -> Vec<String> {
    let rows = [
        ("==", 20),
        ("!=", 20),
        ("===", 30),
        ("inside", 20),
        ("inside range", 30),
        ("order", 40),
        ("minus", 20),
        ("int", 40),
        ("signed", 50),
        ("wide", 60),
        ("?:", 30),
        ("concatenation", 30),
        ("xor", 20),
        ("$past", 21),
        ("$isunknown", 30),
    ];
    rows.iter()
        .map(|(name, at)| format!("T {who} {name} at {} times 1", at + d))
        .collect()
}

/// A constant that only one package declares, through its name and through
/// `pkg::NAME`: both booleans are compiled.
const ONE_PACKAGE: &str = r#"
`timescale 1ps/1ps
package pk;
  typedef enum logic [3:0] {IDLE, RUN, DONE = 4'd9} st_e;
  localparam int LIM = 12;
endpackage
module top;
  import pk::*;
  logic clk = 0;
  logic [3:0] v = 0;
  int c [4] = '{default: 0};
  always #5 clk = ~clk;
  always @(negedge clk) v <= v + 1;
  a0: assert property (@(posedge clk) v != DONE) else c[0]++;
  a1: assert property (@(posedge clk) v != pk::DONE) else c[1]++;
  a2: assert property (@(posedge clk) v != LIM) else c[2]++;
  a3: assert property (@(posedge clk) v != pk::LIM) else c[3]++;
  initial begin #800; $display("T %0d %0d %0d %0d", c[0], c[1], c[2], c[3]); $finish; end
endmodule
"#;

/// Variables of a package, which assertions sample (§16.5.1): `pv` alone
/// declares `own` and `arr`, and both packages declare `v`. Each clock edge
/// writes them, so an unsampled read is one too high.
const VARIABLES: &str = r#"
`timescale 1ps/1ps
package pv;
  typedef struct packed { logic [3:0] h; logic [3:0] l; } b_t;
  logic [7:0] v = 0;
  logic [7:0] own = 0;
  b_t s = 0;
endpackage
package pw;
  logic [7:0] v = 100;
endpackage
module top;
  logic clk = 0;
  int k = 0;
  int f [6] = '{default: 0};
  always #5 clk = ~clk;
  always @(posedge clk) begin
    pv::v = pv::v + 1;
    pw::v = pw::v + 1;
    pv::own = pv::own + 1;
    pv::s = pv::s + 1;
  end
  always @(negedge clk) k = k + 1;
  a0: assert property (@(posedge clk) pv::v == k) else f[0]++;
  a1: assert property (@(posedge clk) pw::v == 100 + k) else f[1]++;
  a2: assert property (@(posedge clk) pv::own == k) else f[2]++;
  a3: assert property (@(posedge clk) pv::s == k) else f[3]++;
  a4: assert property (@(posedge clk) pv::own[3:0] == k[3:0]) else f[4]++;
  a5: assert property (@(posedge clk) k > 0 |-> $past(pv::own) == k - 1) else f[5]++;
  initial begin #800; $display("T %p", f); $finish; end
endmodule
"#;

/// The `T` rows of `source` in every mode, with no program turned off.
#[track_caller]
fn check_rows(name: &str, source: &str, want: &[&str]) {
    let dir = design_dir(name, source);
    for env in MODES {
        let text = run_in(&dir, env, &["--no-cache"]);
        assert_eq!(t_lines(&text), want, "{env:?}:\n{text}");
        assert!(!text.contains("[PURE-DIVERGE]"), "{env:?}:\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_package_variable_is_sampled() {
    check_rows("package_variables", VARIABLES, &["T '{0, 0, 0, 0, 0, 0}"]);
}

#[test]
fn a_name_that_two_packages_declare_keeps_its_package() {
    let mut want = forms("a", 0);
    want.extend(forms("b", 1));
    want.extend(forms("pa::", 0));
    want.extend([
        "T pa:: own import at 21 times 1".to_string(),
        "T pa:: variable at 70 times 1".to_string(),
        "T guard 1 disable 1 sequence 1 property 1".to_string(),
        "T own == at 22 times 1".to_string(),
        "T own === at 32 times 1".to_string(),
    ]);
    want.sort();
    let dir = design_dir("package_names", FORMS);
    for env in MODES {
        let text = run_in(&dir, env, &["--no-cache"]);
        let mut got = t_lines(&text);
        got.sort_unstable();
        assert_eq!(got, want, "{env:?}:\n{text}");
        assert!(!text.contains("[PURE-DIVERGE]"), "{env:?}:\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_package_constant_stays_compiled() {
    let dir = design_dir("package_constant", ONE_PACKAGE);
    for env in MODES {
        let text = run_in(&dir, env, &["--no-cache"]);
        assert_eq!(t_lines(&text), ["T 5 5 5 5"], "{env:?}:\n{text}");
    }
    let text = run_in(&dir, MODES[0], &["--no-cache"]);
    assert_no_divergence(&text, "package_constant");
    assert_evals_add_up(&text, "package_constant");
    assert_eq!(refused(&text), [], "{text}");
    assert_eq!(counter(&text, "compiled="), 4, "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Constants, a label and a struct member that `ps` declares signed and `pu`
/// unsigned, with the same bits. `WRITTEN` is the package that the assertions
/// name, `SCOPE` what the module imports or declares.
const SIGNS: &str = r#"
`timescale 1ps/1ps
package ps;
  parameter logic signed [7:0] K = -8'sd1;
  typedef enum logic signed [3:0] {A = -4'sd3} e_t;
  typedef struct packed { logic signed [7:0] x; logic [3:0] y; } s_t;
  parameter s_t S = '{x: -8'sd15, y: 4'd9};
endpackage
package pu;
  parameter logic [7:0] K = 8'hff;
  typedef enum logic [3:0] {A = 4'hd} e_t;
  typedef struct packed { logic [7:0] x; logic [3:0] y; } s_t;
  parameter s_t S = '{x: 8'hf1, y: 4'd9};
endpackage
module top;
  SCOPE
  logic clk = 0;
  logic signed [7:0] s = 2;
  logic signed [15:0] w = -1;
  int p [8] = '{default: 0}, f [8] = '{default: 0};
  always #5 clk = ~clk;
  a0: assert property (@(posedge clk) WRITTEN::K < 8'sd2) p[0]++; else f[0]++;
  a1: assert property (@(posedge clk) WRITTEN::K < s) p[1]++; else f[1]++;
  a2: assert property (@(posedge clk) WRITTEN::A < 4'sd1) p[2]++; else f[2]++;
  a3: assert property (@(posedge clk) WRITTEN::K == w) p[3]++; else f[3]++;
  a4: assert property (@(posedge clk) (WRITTEN::K >>> 1) == WRITTEN::K) p[4]++; else f[4]++;
  a5: assert property (@(posedge clk) $signed(WRITTEN::K) > WRITTEN::A) p[5]++; else f[5]++;
  a6: assert property (@(posedge clk) s > WRITTEN::K + 8'sd1) p[6]++; else f[6]++;
  a7: assert property (@(posedge clk) WRITTEN::S.x < 0) p[7]++; else f[7]++;
  initial begin
    #1000;
    for (int i = 0; i < 8; i++) $display("T %0d pass %0d fail %0d", i, p[i], f[i]);
    $finish;
  end
endmodule
"#;

/// §11.8.1: `pkg::NAME` has the sign of that package's constant, whatever
/// sign the constant has that the module imports under the name, or its own.
/// The interpreter took the sign of the bare name, and the compiled boolean
/// that of the package: the two differed, and the interpreter's result counts.
#[test]
fn a_package_constant_keeps_its_sign() {
    // Which of the eight pass at every clock edge; the others fail at each.
    let signed = [true; 8];
    let unsigned = [false, false, false, false, false, true, true, false];
    let cases = [
        ("ps", "import pu::*;", signed),
        ("pu", "import ps::*;", unsigned),
        ("ps", "localparam bit [7:0] K = 3, A = 4, S = 5;", signed),
        ("pu", "localparam byte K = -3, A = -4, S = -5;", unsigned),
    ];
    for (i, (written, scope, passes)) in cases.into_iter().enumerate() {
        let source = SIGNS.replace("WRITTEN", written).replace("SCOPE", scope);
        let dir = design_dir(&format!("package_signs_{i}"), &source);
        let want: Vec<String> = passes
            .iter()
            .enumerate()
            .map(|(n, &ok)| {
                let (p, f) = if ok { (100, 0) } else { (0, 100) };
                format!("T {n} pass {p} fail {f}")
            })
            .collect();
        let interpreted: &[(&str, &str)] = &[("XEZIM_METHOD_TIER", "0")];
        for env in MODES.into_iter().chain([interpreted]) {
            let text = run_in(&dir, env, &["--no-cache"]);
            assert_eq!(t_lines(&text), want, "{written}, {scope} {env:?}:\n{text}");
            assert!(
                !text.contains("[PURE-DIVERGE]"),
                "{written}, {scope} {env:?}:\n{text}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
