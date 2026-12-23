//! §9.2.2.2 — `always_comb` re-fires on ELEMENT writes to queues, dynamic
//! arrays, and associative arrays. Reference-validated.
//!
//! Elements of these collections have no dependency edge of their own — a comb
//! read of `q[i]` depends on the collection's `.size` proxy. Whole-container
//! operations (`push_back`, `= new[n]`) resize, which marks the proxy, so they
//! woke readers — but a DIRECT element write (`q[0] = v`, `aa["k"] = v`) only
//! marked the element itself, and the block held its stale value for the rest
//! of the run. Associative arrays were worse: no proxy existed at all, so a
//! comb read of `aa[k]` registered NO dependency.
//!
//! The counters below are written only by their own always_comb, so they prove
//! the block does or does not EXECUTE — not merely what it read.

use xezim::simulate;

fn u(sim: &xezim::compiler::Simulator, n: &str) -> u64 {
    sim.get_signal(n)
        .or_else(|| sim.get_signal(&format!("tb.{}", n)))
        .unwrap_or_else(|| panic!("signal not found: {}", n))
        .to_u64()
        .unwrap_or_else(|| panic!("{} not u64-able (x/z?)", n))
}

#[test]
fn element_writes_wake_comb_readers() {
    let src = r#"
module tb;
  int q[$];
  int da[];
  int aa[string];
  int r_q, n_q, r_da, n_da, r_aa, n_aa;
  always_comb begin n_q++;  r_q  = (q.size()  > 0) ? q[0]   : -1; end
  always_comb begin n_da++; r_da = (da.size() > 0) ? da[0]  : -1; end
  always_comb begin n_aa++; r_aa = aa.exists("k") ? aa["k"] : -1; end
  int q_after, aa_after, da_after;
  initial begin
    q.push_back(11);
    #1 q[0] = 12;
    #1 q_after = r_q;
    da = new[1];
    #1 da[0] = 7;
    #1 da_after = r_da;
    aa["k"] = 9;
    #1 aa_after = r_aa;
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("simulate failed");
    assert_eq!(
        u(&sim, "q_after"),
        12,
        "a queue element write re-fires the reader"
    );
    assert_eq!(
        u(&sim, "da_after"),
        7,
        "a dynamic-array element write re-fires the reader"
    );
    assert_eq!(
        u(&sim, "aa_after"),
        9,
        "an associative element write re-fires the reader"
    );
}

/// A fixed array with a literal `[N]` dimension must NOT be disturbed — that
/// shape also passes through the associative registration on its way to being
/// fixed, and giving it a proxy broke its name resolution.
#[test]
fn fixed_arrays_are_untouched() {
    let src = r#"
module tb;
  logic [9:0] pos [4];
  int r, n;
  always_comb begin n++; r = pos[0] + pos[1]; end
  int after;
  initial begin
    pos[0] = 10'd3;
    pos[1] = 10'd4;
    #1 after = r;
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("simulate failed");
    assert_eq!(
        u(&sim, "after"),
        7,
        "fixed-array comb sensitivity still works"
    );
}

/// §7.9 and §9.2.2.2.1. Reads of sparse rows must follow both changes
/// to the selected row and mutations to its contents.
#[test]
fn associative_row_reads_follow_inserts_replacements_and_deletes() {
    let src = r#"
module tb;
  int rows[1:2][int], plain[int];
  int sel = 2;
  int fixed_n, selected_n, plain_n, val;
  int inserted, replaced, deleted, refilled, cleared;
  always_comb fixed_n = rows[2].num();
  always_comb selected_n = rows[sel].num();
  always_comb plain_n = plain.num();
  always_comb val = rows[2][7];
  initial begin
    #1 rows[2][7] = 5; plain[7] = 4;
    #1 inserted = fixed_n == 1 && selected_n == 1 && plain_n == 1 && val == 5;
    rows[2][7] = 6; sel = 1;
    #1 replaced = fixed_n == 1 && selected_n == 0 && val == 6;
    rows[2].delete(7); plain.delete(7);
    #1 deleted = fixed_n == 0 && plain_n == 0 && val == 0;
    rows[2][7] = 8; plain[7] = 6; sel = 2;
    #1 refilled = fixed_n == 1 && selected_n == 1 && plain_n == 1 && val == 8;
    rows[2].delete(); plain.delete();
    #1 cleared = fixed_n == 0 && selected_n == 0 && plain_n == 0 && val == 0;
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("simulate failed");
    for stage in ["inserted", "replaced", "deleted", "refilled", "cleared"] {
        assert_eq!(u(&sim, stage), 1, "stale associative read at {stage}");
    }
}

/// A variable select spans 81 sparse rows, beyond the dense array
/// sensitivity threshold. The last subscript is an associative key.
#[test]
fn sparse_matrix_reads_follow_the_selected_row() {
    let src = r#"
module tb;
  int a[1:9][1:9][int];
  int sel = 2;
  int count, val, first, second, last;
  always_comb count = a[sel][sel].num();
  always_comb val = a[2][2][7];
  initial begin
    #1 a[2][2][7] = 5;
    #1 first = count == 1 && val == 5;
    a[2][2][7] = 6; sel = 1;
    #1 second = count == 0 && val == 6;
    a[1][1][7] = 8; a[2][2].delete();
    #1 last = count == 1 && val == 0;
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("simulate failed");
    for stage in ["first", "second", "last"] {
        assert_eq!(u(&sim, stage), 1, "stale matrix read at {stage}");
    }
}
