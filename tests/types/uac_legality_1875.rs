//! IEEE 1800-2023 §10.10.1/§10.9.1/§7.8 (#1875 part 1 item 7): the mandatory
//! legality checks for an unpacked array concatenation (UAC). `ty_of` treats
//! a concatenation as an unsigned integral value, so an illegal UAC used to be
//! silently accepted; the reference simulator rejects each of these at
//! elaboration, so xezim must too. The legal forms — a UAC of exactly the
//! fixed target's width (whole array, a slice, a row), a queue/dynamic `{}`,
//! a nested UAC whose flattened element count still matches, and a typed
//! pattern item — must keep working.

use xezim::simulate;

/// Assert that `source` is rejected at lint time (like the reference's
/// elaboration error) and that the message names `needle`.
fn reject(source: &str, needle: &str) {
    let err = simulate(source, 10).err().expect("should be rejected");
    assert!(
        err.contains(needle),
        "expected error containing {needle:?}, got: {err}"
    );
}

/// Assert that `source` simulates, producing exactly the `T|` lines.
fn check(source: &str, expected: &[&str]) {
    let sim = simulate(source, 100).expect("simulate");
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(lines, expected);
}

#[test]
fn empty_concat_into_fixed_array_is_illegal() {
    // §10.10.1: `{}` has 0 elements, a fixed `int a[3]` holds 3.
    reject(
        "module top; int a[3]; initial begin a = {}; $display(\"ok\"); end endmodule",
        "unpacked array concatenation has 0 elements",
    );
}

#[test]
fn short_concat_into_fixed_array_is_illegal() {
    reject(
        "module top; int a[3]; initial begin a = {1, 2}; $display(\"ok\"); end endmodule",
        "unpacked array concatenation has 2 elements",
    );
}

#[test]
fn long_concat_into_fixed_array_is_illegal() {
    reject(
        "module top; int a[3]; initial begin a = {1, 2, 3, 4}; $display(\"ok\"); end endmodule",
        "unpacked array concatenation has 4 elements",
    );
}

#[test]
fn fixed_array_decl_initializer_count_mismatch_is_illegal() {
    // The reference rejects the declaration initializer too.
    reject(
        "module top; int a[3] = {1, 2}; endmodule",
        "unpacked array concatenation has 2 elements",
    );
}

#[test]
fn continuous_assign_count_mismatch_is_illegal() {
    reject(
        "module top; int a[3]; assign a = {1, 2, 3, 4}; endmodule",
        "unpacked array concatenation has 4 elements",
    );
}

#[test]
fn array_operand_expansion_overflows_fixed_target_is_illegal() {
    // `{a2, 3, 4, 5}` with `int a2[2]` flattens to 5 elements; a width-6
    // target holds 6.
    reject(
        "module top; int a2[2]; int a6[6]; initial begin a6 = {a2, 3, 4, 5}; end endmodule",
        "unpacked array concatenation has 5 elements",
    );
}

#[test]
fn slice_target_count_mismatch_is_illegal() {
    // §7.4.5: a slice target's width is its slice size, so the UAC must
    // match it exactly.
    reject(
        "module top; int a[4]; initial begin a[1:2] = {77, 88, 99}; end endmodule",
        "unpacked array concatenation has 3 elements",
    );
}

#[test]
fn assoc_array_target_uac_is_illegal() {
    reject(
        "module top; int aa[int]; initial begin aa = {1, 2}; end endmodule",
        "associative array cannot be assigned an unpacked concatenation",
    );
}

#[test]
fn replication_in_uac_is_illegal() {
    reject(
        "module top; int a[3]; initial begin a = {3{1}}; end endmodule",
        "replication is a packed value",
    );
}

#[test]
fn empty_concat_into_scalar_is_illegal() {
    reject(
        "module top; int x; initial begin x = {}; end endmodule",
        "'{ }' may only be used",
    );
}

#[test]
fn untyped_pattern_inside_uac_is_illegal() {
    reject(
        r#"module top; int a3[3]; int a6[6]; initial begin a6 = {a3, '{4, 5, 6}}; end endmodule"#,
        "untyped assignment pattern cannot appear inside an unpacked array",
    );
}

#[test]
fn exact_count_admin_types_accepted() {
    // Whole array, typed pattern item, array operand, and a nested UAC whose
    // flattened count matches — all accepted by both simulators.
    check(
        r#"
module top;
  typedef int AI3_t[3];
  int A3[3] = '{1, 2, 3};
  int A9[9];
  int a2[2] = '{8, 9};
  int a5[5];
  int a4[4];
  initial begin
    A9 = {A3, 4, AI3_t'{5, 6, 7}, 8, 9};
    a5 = {a2, 3, 4, 5};
    a4 = {A3, {4, 5, 6}};
    $display("T|A9=%p a5=%p a4=%p", A9, a5, a4);
  end
endmodule
"#,
        &["T|A9='{1, 2, 3, 4, 5, 6, 7, 8, 9} a5='{8, 9, 3, 4, 5} a4='{1, 2, 3, 6}"],
    );
}

#[test]
fn nested_self_determined_byte_concat_still_matches() {
    // §10.10.3: a nested `{4'h1, 4'h2}` is one element, so `{b0, {...}}` is
    // 2 elements into `BA[2]` — legal, as the reference verifies.
    check(
        r#"
module top;
  logic [7:0] b0 = 8'hAA;
  logic [7:0] BA [2];
  initial begin
    BA <= {b0, {4'h1, 4'h2}};
    #1 $display("T|ba=%h%h", BA[0], BA[1]);
  end
endmodule
"#,
        &["T|ba=aa12"],
    );
}

#[test]
fn queue_and_dynamic_concat_counts_unbounded() {
    check(
        r#"
module top;
  int q[$];
  int d[];
  initial begin
    q = {1, 2};
    d = {};
    $display("T|q=%0d d=%0d", q.size(), d.size());
  end
endmodule
"#,
        &["T|q=2 d=0"],
    );
}