//! Ratchet for the compile-error (CE) cluster of the a reference simulator `ivtest` suite:
//! illegal SystemVerilog that xezim must REJECT (non-zero exit / elaboration
//! error) rather than silently accept.
//!
//! Each group pins one shared root cause. The snippets are copied (trimmed)
//! from `ivtest/ivltests/*.v`. A handful of LEGAL companion snippets guard the
//! checks against over-rejection — the neighbouring valid form must still
//! compile.

use xezim::simulate;

/// A `ce` design: elaboration/parse must reject it.
fn reject(name: &str, src: &str) {
    let r = simulate(src, 100_000);
    assert!(
        r.is_err(),
        "{name}: expected xezim to REJECT this illegal form, but it compiled"
    );
}

/// A legal design: must still compile (guards against over-rejection).
fn accept(name: &str, src: &str) {
    let r = simulate(src, 100_000);
    assert!(
        r.is_ok(),
        "{name}: expected xezim to ACCEPT this legal form, but it errored: {:?}",
        r.err()
    );
}

// ---------------------------------------------------------------------------
// A. Enum value-domain rules (§6.19) — value overflow, duplicates, negative,
//    non-constant initializer, illegal name-sequence bounds.
// ---------------------------------------------------------------------------

#[test]
fn enum_value_too_large() {
    reject(
        "pr3366217a",
        "module top; enum bit[4:0] {some[4] = 100} val; endmodule",
    );
}

#[test]
fn enum_negative_value_unsigned_base() {
    reject(
        "pr3366217b",
        "module top; enum bit[1:0] {nega = -1, b, c} val; endmodule",
    );
}

#[test]
fn enum_inferred_overflow() {
    reject(
        "pr3366217c",
        "module top; enum bit[1:0] {a = 3, b, c} val; endmodule",
    );
}

#[test]
fn enum_duplicate_values() {
    reject(
        "pr3366217g",
        "module top; enum {red = 1, green, blue = 2} light; endmodule",
    );
}

#[test]
fn enum_bad_name_sequence_bounds() {
    reject(
        "pr3366217d-x",
        "module top; enum {udef1[1'bx:1]} u; endmodule",
    );
    reject("pr3366217d-zero", "module top; enum {zdef[0]} u; endmodule");
    reject("pr3366217d-neg", "module top; enum {ndef[-1]} u; endmodule");
}

#[test]
fn enum_non_constant_initializer() {
    reject(
        "enum_test6",
        "module top; enum {VAL4, XX4 = $time} en4; endmodule",
    );
}

#[test]
fn enum_value_rules_do_not_over_reject() {
    // §6.19: a SIZED negative literal that fits the base width is legal — its
    // bits wrap into the base (`-4'sd1` == 4'b1111 in a 4-bit base).
    accept(
        "enum_test4",
        "module top; enum bit [3:0] {first, second, third, fourth, last = -4'sd1} t;\n\
         initial $display(\"ok\"); endmodule",
    );
    // A normal, in-range enum must compile.
    accept(
        "enum-legal",
        "module top; enum bit[2:0] {A, B, C=3, D} e; initial $display(\"ok\"); endmodule",
    );
}

/// The output of a module that declares `decl` and the enum
/// `enum base { members }`, and displays its members `A` and `B`.
fn enum_a_b(decl: &str, base: &str, members: &str) -> Result<String, String> {
    let src = format!(
        "module top; {decl} typedef enum {base} {{ {members} }} e_t;\n\
         initial $display(\"%0d %0d\", A, B); endmodule"
    );
    let sim = simulate(&src, 10)?;
    Ok(sim.output.iter().map(|o| o.message.as_str()).collect())
}

/// §6.19: the value of a member is cast to the base type, and it is out of
/// range only if the cast discards a bit that matters. A value as wide as the
/// base loses none, whatever its sign: `3'(R)` keeps the sign of the `int` `R`
/// (§6.24.1), so it is -4, and the member is 4. Its width and its sign are its
/// own (§11.6.1, §11.8.1), not those of a 64-bit integer.
#[test]
fn enum_value_that_fits_its_base_is_legal() {
    let r = "localparam int R = 4;";
    let s = "localparam logic signed [2:0] S = -4;";
    let (u3, s3) = ("logic [2:0]", "logic signed [2:0]");
    let mut wrong = Vec::new();
    for (decl, base, members, want) in [
        // Casts to the width of the base.
        (r, u3, "A = 3'(R), B", "4 5"),
        (
            "localparam int R = 4; localparam int W = 3;",
            u3,
            "A = W'(R), B",
            "4 5",
        ),
        ("localparam int R = 12;", u3, "A = 3'(R), B", "4 5"),
        (
            "localparam int R = 4; typedef logic signed [2:0] t;",
            u3,
            "A = t'(R), B",
            "4 5",
        ),
        (
            "localparam logic [2:0] R = 4;",
            u3,
            "A = signed'(R), B",
            "4 5",
        ),
        (
            "localparam int R = 1;",
            "logic",
            "A = 1'(R), B = 1'b0",
            "1 0",
        ),
        ("", "byte unsigned", "A = byte'(200), B", "200 201"),
        (
            "",
            "int unsigned",
            "A = int'(-4), B",
            "4294967292 4294967293",
        ),
        // Other signed values as wide as the base.
        (s, u3, "A = S, B", "4 5"),
        (s, u3, "A = (S < 0) ? S : 3'sd1, B", "4 5"),
        (
            "typedef enum logic signed [2:0] {Q = -4} q_t;",
            u3,
            "A = Q, B",
            "4 5",
        ),
        ("", u3, "A = $signed(3'b100), B", "4 5"),
        ("", u3, "A = -(3'sd4), B", "4 5"),
        ("", u3, "A = ~3'sd3, B", "4 5"),
        ("", "int unsigned", "A = -4, B", "4294967292 4294967293"),
        (
            "function automatic logic signed [2:0] f(int x); return 3'(x); endfunction",
            u3,
            "A = f(4), B",
            "4 5",
        ),
        // A 64-bit unsigned value with its top bit set.
        (
            "",
            "logic [63:0]",
            "A = {32'hFFFF_FFFF, 32'h0}, B",
            "18446744069414584320 18446744069414584321",
        ),
        // The operands of an operator set its width and its sign.
        (r, u3, "A = 3'(R) + 3'sd1, B", "5 6"),
        (r, u3, "A = 3'(R) + 3'd1, B", "5 6"),
        (r, u3, "A = 3'(R) / 3'd2, B", "2 3"),
        (r, u3, "A = 3'(R) >> 1, B", "2 3"),
        ("", u3, "A = 4'd8 + 4'd9, B", "1 2"),
        // Unsigned values in a signed base.
        (
            "localparam int unsigned R = 4;",
            s3,
            "A = 3'(R), B",
            "-4 -3",
        ),
        ("", s3, "A = {1'b1, 2'b00}, B", "-4 -3"),
        ("", s3, "A = {2'b11, 2'b00}, B", "-4 -3"),
        ("", "int", "A = 'hFFFF_FFF0, B", "-16 -15"),
        // The count goes on from the member's value.
        ("localparam int R = 5;", u3, "Z, Y, A = 3'(R), C, B", "5 7"),
        (r, u3, "Z = 3, A = 3'(R), C[2], B", "4 7"),
    ] {
        let got = enum_a_b(decl, base, members);
        if got.as_deref() != Ok(want) {
            wrong.push(format!(
                "{decl} enum {base} {{{members}}}: want {want}, got {got:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// §6.19: a value that loses a nonzero bit in the cast to an unsigned base, or
/// a bit unlike the sign bit of the result in the cast to a signed base, is an
/// error. So are a count that passes the end of the range and two equal
/// values, also after a value that wraps.
#[test]
fn enum_value_that_its_base_cuts_is_rejected() {
    let r = "localparam int R = 4;";
    let (u3, s3) = ("logic [2:0]", "logic signed [2:0]");
    let mut wrong = Vec::new();
    for (decl, base, members, want) in [
        ("", u3, "A = -4, B", "negative value"),
        ("", u3, "A = 8, B", "too large"),
        ("localparam int S = -4;", u3, "A = S, B", "negative value"),
        (
            "localparam logic signed [3:0] S = -4;",
            u3,
            "A = S, B",
            "negative value",
        ),
        ("", u3, "A = $signed(4'b1100), B", "negative value"),
        ("", u3, "A = ~3, B", "negative value"),
        // The 32-bit `1` widens the sum, and -3 loses ones.
        (r, u3, "A = 3'(R) + 1, B", "negative value"),
        (r, u3, "A = 4'(R + 8), B", "negative value"),
        ("", u3, "A = {2'b11, 2'b00}, B", "too large"),
        ("", "logic [30:0]", "A = -4, B", "negative value"),
        ("", s3, "A = 4, B", "too large"),
        ("", s3, "A = -5, B", "negative value"),
        ("", s3, "A = {2'b01, 2'b00}, B", "too large"),
        ("localparam int R = 7;", u3, "A = 3'(R), B", "overflowed"),
        (r, u3, "A = 3'(R), B = 4", "same value"),
        (r, u3, "A = 3, B, C = 3'(R)", "same value"),
    ] {
        match enum_a_b(decl, base, members) {
            Err(e) if e.contains(want) => {}
            got => wrong.push(format!(
                "{decl} enum {base} {{{members}}}: want {want}, got {got:?}"
            )),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The same member (§6.19) in an instance whose parameter sets the width of
/// the base, in a package and in a class.
#[test]
fn enum_value_that_fits_its_base_in_every_scope() {
    let src = r#"
package p;
  localparam int R = 4;
  typedef enum logic [2:0] { PA = 3'(R), PB } p_t;
endpackage
class c;
  localparam int R = 4;
  typedef enum logic [2:0] { CA = 3'(R), CB } c_t;
endclass
module dm #(parameter int N = 1);
  localparam int DBG = 4 - 1;
  localparam int RST = DBG + N;
  localparam int W = $clog2(RST + 2);
  typedef enum logic [W-1:0] { FETCH, ROM, SBA, DEBUG, RESET = W'(RST), LAST } e_t;
  logic [LAST:0] en;
  e_t e;
  initial begin
    en = '0;
    en[RESET] = 1;
    e = RESET;
    #N $display("%0d %0d %0d %b %s %0d", W, RESET, LAST, en, e.name(), e);
  end
endmodule
module top;
  import p::*;
  dm u();
  dm #(.N(4)) v();
  initial $display("%0d %0d %0d %0d", PA, PB, c::CA, c::CB);
endmodule
"#;
    let sim = simulate(src, 10).unwrap_or_else(|e| panic!("{e}"));
    let got: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(
        got,
        ["4 5 4 5", "3 4 5 010000 RESET 4", "4 7 8 010000000 RESET 7",]
    );
}

// ---------------------------------------------------------------------------
// B. Block / fork end labels (§9.3.4) — an end label must match the name.
// ---------------------------------------------------------------------------

#[test]
fn named_begin_end_label_mismatch() {
    reject(
        "named_begin_fail",
        "module top; initial begin : named_begin\n $display(\"x\");\n end : wrong_name\nendmodule",
    );
}

#[test]
fn named_fork_end_label_mismatch() {
    reject(
        "named_fork_fail",
        "module top; initial fork : named_begin\n $display(\"x\");\n join : wrong_name\nendmodule",
    );
}

#[test]
fn matching_end_label_ok() {
    accept(
        "named_begin_ok",
        "module top; initial begin : nb\n $display(\"ok\");\n end : nb\nendmodule",
    );
}

// ---------------------------------------------------------------------------
// C. Queue bounds (§7.10) — must be a defined, non-negative constant.
// ---------------------------------------------------------------------------

#[test]
fn queue_bound_illegal() {
    reject("sv_queue_vec-neg", "module top; int q1 [$:-1]; endmodule");
    reject("sv_queue_vec-undef", "module top; int q2 [$:'X]; endmodule");
    reject(
        "sv_queue_vec-nonconst",
        "module top; int bound = 2; int q3 [$:bound]; endmodule",
    );
}

#[test]
fn queue_bound_legal() {
    accept(
        "queue-ok",
        "module top; int q [$]; int qb [$:7]; initial $display(\"ok\"); endmodule",
    );
}

// ---------------------------------------------------------------------------
// D. Wildcard-equality operand type (§11.4.6) — integral operands only.
// ---------------------------------------------------------------------------

#[test]
fn wildcard_cmp_real_operand() {
    reject(
        "wild_cmp_err",
        "module top; parameter weq1 = 2'b01 ==? 0.0; endmodule",
    );
}

#[test]
fn wildcard_cmp_real_string_signal() {
    reject(
        "wild_cmp_err2-real",
        "module top; reg [1:0] rv; real rl; reg res;\n\
         initial res = rl ==? rv; endmodule",
    );
    reject(
        "wild_cmp_err2-string",
        "module top; reg [1:0] rv; string st; reg res;\n\
         initial res = st ==? rv; endmodule",
    );
}

#[test]
fn wildcard_cmp_integral_ok() {
    accept(
        "wild_cmp-ok",
        "module top; reg [1:0] a, b; reg r; initial r = a ==? b; endmodule",
    );
}

// ---------------------------------------------------------------------------
// E. Program-block contents (§24.3) — no always / module instantiation.
// ---------------------------------------------------------------------------

#[test]
fn program_illegal_always() {
    reject(
        "program_hello2",
        "program main (); initial $display(\"x\"); always #1 $finish; endprogram",
    );
}

#[test]
fn program_illegal_module_inst() {
    reject(
        "program5b",
        "module test(input wire foo); initial $display(\"x\", foo); endmodule\n\
         program main; reg foo = 1; test dut(foo); endprogram",
    );
}

// ---------------------------------------------------------------------------
// F. Illegal dimensions (§7.4) — unsized packed `[]`, zero-size unpacked.
// ---------------------------------------------------------------------------

#[test]
fn unsized_packed_dim() {
    reject("br_ml20181012b", "module test(); reg [] illegal; endmodule");
}

#[test]
fn zero_size_unpacked_dim() {
    reject("br_ml20181012d", "module test(); reg illegal[0]; endmodule");
}

// ---------------------------------------------------------------------------
// G. Port connections (§23.3.2) — named/implicit/wildcard must resolve.
// ---------------------------------------------------------------------------

const M_AB: &str = "module m(input a, output b); assign b = a; endmodule\n";

#[test]
fn named_port_not_in_module() {
    reject(
        "implicit-port3",
        &format!("{M_AB} module top; reg a; wire b; wire c; m foo(.a, .b, .c); endmodule"),
    );
}

#[test]
fn implicit_port_missing_signal() {
    reject(
        "implicit-port2",
        &format!("{M_AB} module top; reg a; m foo(.a, .b); endmodule"),
    );
}

#[test]
fn wildcard_port_missing_signal() {
    reject(
        "implicit-port6",
        &format!("{M_AB} module top; reg a; m foo(.*); endmodule"),
    );
}

#[test]
fn port_connections_legal() {
    accept(
        "ports-ok",
        &format!("{M_AB} module top; reg a; wire b; m foo(.a, .b); endmodule"),
    );
    // `.*` where every port has a same-named signal must compile.
    accept(
        "wildcard-ok",
        &format!("{M_AB} module top; reg a; wire b; m foo(.*); endmodule"),
    );
}

// ---------------------------------------------------------------------------
// H. `new[]` array constructor target (§7.5) — dynamic arrays only.
// ---------------------------------------------------------------------------

#[test]
fn new_array_to_fixed_target() {
    reject(
        "sv_new_array_error",
        "module test(); logic [1:0] array = new[4]; endmodule",
    );
}

#[test]
fn new_array_to_dynamic_ok() {
    accept(
        "new-array-ok",
        "module test(); int dyn[] = new[4]; initial $display(\"ok\"); endmodule",
    );
}

// ---------------------------------------------------------------------------
// I. Subroutine output/inout port default (§13.5.3). The 1800-2017 wording
//    disallowed it; 1800-2023 allows it (the default is the actual an
//    omitted argument copies back to), and the reference simulator accepts it.
// ---------------------------------------------------------------------------

#[test]
fn output_port_default_accepted() {
    accept(
        "sv_port_default14",
        "module test(); integer b;\n\
         task k(input integer i = 0, output integer j = b); j = i; endtask endmodule",
    );
}

// ---------------------------------------------------------------------------
// J. Constructor `super.new(...)` ordering (§8.15) — must be first.
// ---------------------------------------------------------------------------

#[test]
fn super_new_not_first() {
    reject(
        "br_gh390a",
        "package p;\n\
           class base; function new(); endfunction endclass\n\
           class derived extends base;\n\
             function new();\n\
               $display(\"before\");\n\
               super.new();\n\
             endfunction\n\
           endclass\n\
         endpackage",
    );
}

#[test]
fn super_new_first_ok() {
    accept(
        "super-new-ok",
        "package p;\n\
           class base; function new(); endfunction endclass\n\
           class derived extends base;\n\
             function new();\n\
               super.new();\n\
               $display(\"after\");\n\
             endfunction\n\
           endclass\n\
         endpackage\n\
         module top; initial $display(\"ok\"); endmodule",
    );
}
