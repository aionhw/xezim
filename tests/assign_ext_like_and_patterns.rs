//! [#1874 §10.7–§10.9] Assignment extension/truncation and assignment-like
//! contexts: signed X/Z MSB extension, LHS-unsignedness not leaking into the
//! RHS of `?:` struct aggregates, `default:` correspondences evaluating
//! self-determined rather than context-determined, wrapped-pattern parameter
//! initializers (const `?:` / typed casts), integer-atom keyed patterns, and
//! unpacked-subarray type keys.
//!
//! Expected lines validated byte-for-byte against the reference simulator.
//! One commercial camp treats a `default:` wrap as context-determined; the
//! LRM text and the reference I align with agree it is self-determined.

use std::path::PathBuf;
use std::process::Command;

fn xezim() -> String {
    env!("CARGO_BIN_EXE_xezim").to_string()
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xezim_1874_{}_{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(tag: &str, src: &str) -> Vec<String> {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .filter(|l| l.trim_start().starts_with("R|"))
        .map(|l| l.trim_start().trim_start_matches("R|").trim().to_string())
        .collect()
}

#[test]
fn signed_xz_msb_extends_in_assign_and_casts() {
    // §10.7 / §11.8.3: a signed value whose MSB is X/Z widens with X/Z, not
    // zero, in AST continuous assigns and in 4-state static casts.
    let src = r#"
module top;
  logic signed [3:0] sx = 4'sbx000;
  logic [7:0] u;
  logic [7:0] cast_v;
  localparam logic [7:0] LP_CAST = integer'(4'sbx000);
  assign #1 u = sx;
  initial begin
    cast_v = integer'(sx);
    #2;
    $display("R| u=%b cast_v=%b LP_CAST=%b", u, cast_v, LP_CAST);
    $finish;
  end
endmodule
"#;
    let got = run("signed_xz", src);
    assert_eq!(got, vec!["u=xxxxx000 cast_v=xxxxx000 LP_CAST=xxxxx000"]);
}

#[test]
fn ternary_struct_literal_keeps_rhs_signednes() {
    // §10.7 / §11.8.2: the target type's unsignedness must not force the RHS
    // of a `?:` aggregate untagged to zero-extend a signed narrower item.
    let src = r#"
module top;
  typedef struct { logic [7:0] v; } st_t;
  logic sel = 1'bx;
  logic signed [3:0] s4 = 4'shF;
  st_t st;
  initial begin
    st = sel ? '{s4} : '{s4};
    #1;
    $display("R| st.v=%h", st.v);
    $finish;
  end
endmodule
"#;
    let got = run("ternary_struct", src);
    assert_eq!(got, vec!["st.v=ff"]);
}

#[test]
fn default_correspondence_is_self_determined() {
    // §10.8: a `default:` correspondence is not an assignment-like context,
    // so `4'hF + 4'h1` self-determines to `4'h0` (not `8'h10`).
    let src = r#"
module top;
  logic [7:0] def_a[0:1];
  logic [7:0] pos_a[0:1];
  localparam logic [7:0] LP_POS[0:1] = '{4'hF + 4'h1, 4'h2};
  localparam logic [7:0] LP_DEF[0:1] = '{default: 4'hF + 4'h1};
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } ps_t;
  ps_t ps;
  initial begin
    def_a = '{default: 4'hF + 4'h1};
    pos_a = '{4'hF + 4'h1, 4'h2};
    ps = '{default: 4'hF + 4'h1};
    #1;
    $display("R| def_a=%h %h pos_a=%h %h LP_DEF=%h LP_POS=%h ps=%h",
        def_a[0], def_a[1], pos_a[0], pos_a[1], LP_DEF[0], LP_POS[0], ps);
    $finish;
  end
endmodule
"#;
    let got = run("default_self", src);
    assert_eq!(
        got,
        // default self-determines to 0; positional items keep the 8-bit
        // (assignment-like) context.
        vec!["def_a=00 00 pos_a=10 02 LP_DEF=00 LP_POS=10 ps=00"]
    );
}

#[test]
fn const_default_descends_into_nested_packed_struct() {
    // §10.9.2: a `default:` reaching a packed member that is itself a packed
    // struct (`sub` below) applies recursively to that member's own members,
    // not as a whole container value.
    let src = r#"
module top;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } ps_t;
  typedef struct packed { ps_t sub; logic [3:0] tail; } outer_ps_t;
  localparam outer_ps_t LP_PS = '{default: 4'h1};
  initial begin
    $display("R| LP_PS=%h", LP_PS);
    $finish;
  end
endmodule
"#;
    let got = run("default_descend", src);
    assert_eq!(got, vec!["LP_PS=111"]);
}

#[test]
fn unpacked_subarray_type_key_fills_rows() {
    // §10.9.1/§10.9.2: a `type:` key naming the WHOLE element of an unpacked
    // subarray (`row_t` of `typedef int row_t[2]`) fills every row with that
    // value, both for a continuous whole-array assignment and for an unpacked
    // array parameter initializer. The key's unpacked dimensions must be
    // combined with the declarator's (§7.4.5): `row_t LPK[2]` is a `[2][2]`
    // array, not a flattened `[2]`.
    let src = r#"
module top;
  typedef int row_t[2];
  row_t m[2];
  assign m = '{row_t: '{7, 8}};
  localparam row_t LPK[2] = '{row_t: '{7, 8}};
  initial begin
    #1;
    $display("R| m=%0d,%0d,%0d,%0d", m[0][0], m[0][1], m[1][0], m[1][1]);
    $display("R| LPK=%0d,%0d,%0d,%0d", LPK[0][0], LPK[0][1], LPK[1][0], LPK[1][1]);
    $finish;
  end
endmodule
"#;
    let got = run("subarray_type_key", src);
    assert_eq!(got, vec!["m=7,8,7,8", "LPK=7,8,7,8"]);
}

#[test]
fn keyword_typed_pattern_prefixes() {
    // §10.9.1/§10.9.2: a built-in type used directly as a typed assignment
    // pattern prefix — `integer'{...}` / `int'{...}` (the lexer folds `'{`
    // into one token), not just `T'{...}` for a typedef name.
    let src = r#"
module top;
  logic [31:0] a;
  logic [7:0] c;
  initial begin
    a = integer'{31:1, 0:1, default:0};
    c = int'{7:1, default:0};
    $display("R| a=%0d c=%0d", a, c);
    $finish;
  end
endmodule
"#;
    let got = run("keyword_typed_pattern", src);
    assert_eq!(got, vec!["a=2147483649 c=128"]);
}

#[test]
fn integer_atom_param_and_conditional_cast_patterns() {
    // Item 4 (§10.8/§10.9): `integer`-atom keyed param patterns, and
    // assignment patterns wrapped in a constant conditional or a typed cast
    // keep their target type as context instead of evaluating the pattern
    // context-less to 0.
    let src = r#"
module top;
  typedef struct { int a; int b; } ust_t;
  localparam integer LPI = '{31:1, 0:1, default:0};
  localparam ust_t LPU = 1 ? '{1, 2} : '{3, 4};
  localparam ust_t LPC = ust_t'('{a: 7, b: 8});
  initial begin
    $display("R| LPI=%0d LPU=%0d,%0d LPC=%0d,%0d", LPI, LPU.a, LPU.b, LPC.a, LPC.b);
    $finish;
  end
endmodule
"#;
    let got = run("integer_atom_cond_cast", src);
    assert_eq!(
        got,
        vec!["LPI=-2147483647 LPU=1,2 LPC=7,8"]
    );
}

#[test]
fn runtime_cast_and_fn_return_patterns() {
    // Item 4 (§10.8/§10.9): a runtime typed cast of an unpacked-struct
    // pattern places it memberwise, and a `return '{...}` of a keyed pattern
    // for an `integer` return type packs to the atom's width.
    let src = r#"
module top;
  typedef struct { int a; int b; } ust_t;
  ust_t rt_cast;
  function integer f_int();
    return '{31:1, 0:1, default:0};
  endfunction
  initial begin
    rt_cast = ust_t'('{a: 9, b: 10});
    $display("R| rt=%0d,%0d fi=%0d", rt_cast.a, rt_cast.b, f_int());
    $finish;
  end
endmodule
"#;
    let got = run("runtime_cast_fn_ret", src);
    assert_eq!(got, vec!["rt=9,10 fi=-2147483647"]);
}
/// Run xezim on `src` and assert it REJECTS the design (non-zero exit),
/// returning the full stderr for message assertions. Used for the §10.9
/// diagnostics that the reference simulators reject (assignment patterns on
/// the LHS, mixed positional/keyed items, trailing items after a replication,
/// unknown or duplicate struct member keys, out-of-range array index keys).
fn run_expect_err(tag: &str, src: &str) -> String {
    let d = scratch(tag);
    std::fs::write(d.join("tb.sv"), src).unwrap();
    let out = Command::new(xezim())
        .current_dir(&d)
        .args(["-s", "top", "tb.sv"])
        .output()
        .expect("run xezim");
    assert!(
        !out.status.success(),
        "expected xezim to reject the design, but it succeeded\nstdout:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stderr).to_string()
}

#[test]
fn pattern_on_lhs_is_rejected() {
    // Item 6 (§10.9): an assignment pattern on the LHS of an assignment
    // without a cast is rejected by the reference simulators — both directly
    // and from inside a function body.
    let src = r#"
module top;
  typedef struct { int a; int b; } st;
  st s;
  function void set();
    '{s.a, s.b} = '{1, 2};
  endfunction
  initial begin
    set();
    $finish;
  end
endmodule
"#;
    let err = run_expect_err("item6_lhs_fn", src);
    assert!(
        err.contains("not allowed on the left-hand side"),
        "stderr: {err}"
    );
}

#[test]
fn mixed_positional_keyed_pattern_is_rejected() {
    // Item 11 (§10.9): `'{1, b: 2}` mixes positional and keyed items.
    let src = r#"
module top;
  typedef struct { int a; int b; } st;
  st s;
  initial begin
    s = '{1, b: 2};
    $finish;
  end
endmodule
"#;
    let err = run_expect_err("item11_mixed", src);
    assert!(
        err.contains("cannot mix positional and keyed items"),
        "stderr: {err}"
    );
}

#[test]
fn trailing_items_after_replication_is_rejected() {
    // Item 11 (§10.10): `'{2{1}, 2}` has items after the replication.
    let src = r#"
module top;
  logic [1:0] a[3];
  initial begin
    a = '{2{1}, 2};
    $finish;
  end
endmodule
"#;
    let err = run_expect_err("item11_trailing", src);
    assert!(
        err.contains("items after a replication are not allowed"),
        "stderr: {err}"
    );
}

#[test]
fn unknown_and_duplicate_struct_member_keys_are_rejected() {
    // Item 11 (§10.9.2): an unknown member and a duplicate member key.
    let unk = r#"
module top;
  typedef struct { int a; int b; } st;
  st s;
  initial begin
    s = '{a: 1, zz: 2};
    $finish;
  end
endmodule
"#;
    let dup = r#"
module top;
  typedef struct { int a; int b; } st;
  st s;
  initial begin
    s = '{a: 1, a: 2, b: 3};
    $display("R| s=%0d,%0d", s.a, s.b);
    $finish;
  end
endmodule
"#;
    let e1 = run_expect_err("item11_unk", unk);
    assert!(e1.contains("unknown struct member 'zz'"), "stderr: {e1}");
    let lines = run("item11_dup", dup);
    assert!(
        lines.iter().any(|l| l == "s=2,3"),
        "stdout: {lines:?}"
    );
}

#[test]
fn out_of_range_array_index_key_is_rejected() {
    // Item 11 (§10.9.2): `'{9: 1, default: 0}` keys element 9 of a 2-elem
    // array, which the reference rejects as out of range.
    let src = r#"
module top;
  logic [1:0] a[2];
  initial begin
    a = '{9: 1, default: 0};
    $finish;
  end
endmodule
"#;
    let err = run_expect_err("item11_outofrange", src);
    assert!(err.contains("out of range"), "stderr: {err}");
}

#[test]
fn untyped_pattern_illegal_in_non_assignment_like_contexts() {
    // Item 5 (§10.9): an untyped `'{...}` is only legal where the context
    // supplies its type. As a print-task argument, a binary arithmetic
    // operand, or an `if` condition the reference simulators reject it.
    let print_arg = r#"
module top;
  initial begin
    $display("%p", '{1, 2});
    $finish;
  end
endmodule
"#;
    let arith = r#"
module top;
  integer r;
  initial begin
    r = '{1, 2} + 1;
    $finish;
  end
endmodule
"#;
    let cond = r#"
module top;
  initial begin
    if ('{1, 2}) $display("R| yes");
    $finish;
  end
endmodule
"#;
    let e = run_expect_err("item5_print", print_arg);
    assert!(
        e.contains("not allowed in this non-assignment-like context"),
        "stderr: {e}"
    );
    let e = run_expect_err("item5_arith", arith);
    assert!(
        e.contains("not allowed in this non-assignment-like context"),
        "stderr: {e}"
    );
    let e = run_expect_err("item5_cond", cond);
    assert!(
        e.contains("not allowed in this non-assignment-like context"),
        "stderr: {e}"
    );
}

#[test]
fn untyped_pattern_legal_in_assignment_like_and_call_contexts() {
    // Item 5 calibration: a bare pattern is reference-accepted as the RHS of
    // an assignment, the operand of a `?:` whose result is assigned, and a
    // direct argument of a user function call (the formal types it).
    let src = r#"
module top;
  typedef struct { int a; int b; } st_t;
  function automatic int sum(st_t s);
    return s.a + s.b;
  endfunction
  st_t s;
  st_t t;
  integer r;
  logic sel = 1'b1;
  initial begin
    s = '{1, 2};
    t = sel ? '{3, 4} : '{5, 6};
    r = sum('{7, 8});
    $display("R| s=%0d,%0d t=%0d,%0d r=%0d", s.a, s.b, t.a, t.b, r);
    $finish;
  end
endmodule
"#;
    let got = run("item5_legal", src);
    assert_eq!(got, vec!["s=1,2 t=3,4 r=15"]);
}

#[test]
fn array_pattern_illegal_index_keys_rejected() {
    // Item 11 (§10.9.2): assignment-pattern index keys over an unpacked array
    // must be unique constant expressions. The reference simulator rejects a
    // duplicate index key ("Same index is specified more than once") and an
    // index key that is a runtime variable ("Array pattern key should be
    // constant expression"); xezim now reports the same two categories.
    let dup = r#"
module top;
  int a[3] = '{0: 1, 0: 2, default: 0};
  initial begin $display("never"); end
endmodule
"#;
    let e = run_expect_err("item11_arrdup", dup);
    assert!(
        e.contains("duplicate index key 0"),
        "stderr: {e}"
    );

    let nk = r#"
module top;
  int k;
  int a[3] = '{k: 5, default: 0};
  initial begin $display("never"); end
endmodule
"#;
    let e = run_expect_err("item11_nonconst", nk);
    assert!(
        e.contains("index key 'k' is not a constant expression"),
        "stderr: {e}"
    );

    // A parameter (or localparam) index key is legal and must NOT be flagged.
    let ok = r#"
module top;
  localparam int LK = 1;
  int a[3] = '{LK: 7, default: 0};
  initial begin $display("R| a=%0d,%0d,%0d", a[0], a[1], a[2]); $finish; end
endmodule
"#;
    assert_eq!(run("item11_param_ok", ok), vec!["a=0,7,0"]);

    // Item 10 (§10.9.2): an enum-member identifier is a constant expression and
    // is a legal array-pattern index key (Questa and Xcelium both accept it).
    let eok = r#"
module top;
  typedef enum { A, B } en_t;
  en_t e;
  int m[2];
  initial begin
    m = '{A: 7, B: 8};
    e = B;
    $display("R| m=%0d,%0d mB=%0d", m[0], m[1], m[e]); $finish;
  end
endmodule
"#;
    assert_eq!(run("item10_enumkey_ok", eok), vec!["m=7,8 mB=8"]);
}
