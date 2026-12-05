//! IEEE 1800-2023 §7.12–§7.12.5 array manipulation method compile-time legality checks:
//! - `find`/`find_index`/`find_first`/`find_first_index`/`find_last`/`find_last_index` and
//!   `map` require a `with` clause (#24)
//! - Iterator arguments (`min(x)`, `unique(x)`, `sort(x)`, `sum(x)`) without a `with` clause
//!   are rejected (#24)
//! - `reverse` and `shuffle` with a `with` clause or arguments are rejected (#24)
//! - Ordering methods (`sort`, `rsort`, `reverse`, `shuffle`) on associative arrays are
//!   rejected (#24)
//! - Void ordering methods (`sort`, `rsort`, `reverse`, `shuffle`) used in an expression are
//!   rejected (#24)
//! - Array reductions (`sum`, `product`, `and`, `or`, `xor`) over `string` elements or `with`
//!   expressions, and bitwise reductions (`and`, `or`, `xor`) over `real` elements or `with`
//!   expressions, are rejected (#24)

use xezim::simulate;

fn sim_lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("legal design should compile and simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

fn rejected(src: &str) -> String {
    match simulate(src, 100) {
        Ok(sim) => panic!(
            "expected design to be rejected:\n{src}\noutput: {:?}",
            sim.output
        ),
        Err(e) => e,
    }
}

#[test]
fn accepts_valid_array_manip_methods_and_with_clauses() {
    let out = sim_lines(
        r#"
module top;
  int a[3] = '{3, 1, 2};
  real ra[2] = '{1.5, 2.5};
  string sa[2] = '{"hi", "there"};
  int q[$];

  initial begin
    a.sort();
    a.rsort(x) with (x);
    a.reverse();
    q = a.find(x) with (x > 1);
    q = a.map(x) with (x * 2);
    $display("OK %0d %0d %0d %f", q.size(), a.sum(), sa.sum(s) with (s.len()), ra.sum());
  end
endmodule
"#,
    );
    assert!(
        out.iter().any(|l| l == "OK 3 6 7 4.000000"),
        "unexpected output: {out:?}"
    );
}

#[test]
fn rejects_missing_with_clause_on_find_and_map() {
    rejected("module top; int a[3]; int q[$]; initial q = a.find(); endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.find; endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.find_index(); endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.find_first(); endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.find_first_index(); endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.find_last(); endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.find_last_index(); endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.map(); endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.map(x); endmodule");
}

#[test]
fn rejects_iterator_arg_without_with_and_with_on_reverse_shuffle() {
    // Iterator argument without `with` clause
    rejected("module top; int a[3]; int q[$]; initial q = a.min(x); endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.max(x); endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.unique(x); endmodule");
    rejected("module top; int a[3]; int q[$]; initial q = a.unique_index(x); endmodule");
    rejected("module top; int a[3]; initial a.sort(x); endmodule");
    rejected("module top; int a[3]; initial a.rsort(x); endmodule");
    rejected("module top; int a[3]; int s; initial s = a.sum(x); endmodule");

    // `reverse` / `shuffle` with `with` clause or arguments
    rejected("module top; int a[3]; initial a.reverse() with (item); endmodule");
    rejected("module top; int a[3]; initial a.shuffle() with (item); endmodule");
    rejected("module top; int a[3]; initial a.reverse(x); endmodule");
    rejected("module top; int a[3]; initial a.shuffle(x); endmodule");
}

#[test]
fn rejects_ordering_on_associative_arrays_and_void_ordering_in_expressions() {
    // Ordering methods on associative arrays
    rejected("module top; int aa[int]; initial aa.sort(); endmodule");
    rejected("module top; int aa[int]; initial aa.rsort(); endmodule");
    rejected("module top; int aa[int]; initial aa.reverse(); endmodule");
    rejected("module top; int aa[string]; initial aa.shuffle(); endmodule");

    // Void ordering methods used in an expression
    rejected("module top; int a[3]; int x; initial x = a.sort(); endmodule");
    rejected("module top; int a[3]; int x; initial x = a.rsort() with (item); endmodule");
    rejected("module top; int a[3]; int x; initial x = a.reverse(); endmodule");
    rejected("module top; int a[3]; int x; initial x = a.shuffle(); endmodule");
}

#[test]
fn rejects_string_reductions_and_real_bitwise_reductions() {
    // String reductions
    rejected("module top; string sa[2]; string s; initial s = sa.sum(); endmodule");
    rejected("module top; string sa[2]; string s; initial s = sa.product(); endmodule");
    rejected("module top; int a[2]; int s; initial s = a.sum() with (\"abc\"); endmodule");
    rejected("module top; string sa[2]; int s; initial s = sa.or() with (item); endmodule");

    // Bitwise reductions on real arrays or real `with` expressions
    rejected("module top; real ra[2]; real r; initial r = ra.and(); endmodule");
    rejected("module top; real ra[2]; real r; initial r = ra.or(); endmodule");
    rejected("module top; real ra[2]; real r; initial r = ra.xor(); endmodule");
    rejected("module top; int a[2]; real r; initial r = a.and() with (1.5); endmodule");
    rejected("module top; int a[2]; real r; initial r = a.xor(x) with (real'(x)); endmodule");
}
