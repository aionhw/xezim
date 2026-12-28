//! Issue #2515: writing one element of an unpacked array member through a
//! new associative-array key must allocate the associative entry (§7.8.6).
//!
//! This covers the numeric-key struct row, the string-key struct row, and a
//! struct member with two fixed dimensions. After the leaf write, `num()`,
//! `exists()`, and reading the member back must all observe the entry and its
//! value. A plain associative array whose element is a fixed array is retained
//! as a positive control for the non-struct storage path.

use xezim::simulate;

const DESIGN: &str = r#"
module tb;
  typedef struct { int id; int v[3]; } s_t;
  typedef struct { int mm[2][3]; } t_t;

  s_t by_int[int];
  s_t by_str[string];
  t_t grid[int];
  int plain[int][3];

  int ok;

  initial begin
    by_int[5].v[2] = 8;
    by_str["k"].v[1] = 9;
    grid[3].mm[1][2] = 7;
    plain[4][2] = 6;

    ok = by_int.num() == 1
      && by_int.exists(5)
      && by_int[5].v[2] == 8
      && by_str.num() == 1
      && by_str.exists("k")
      && by_str["k"].v[1] == 9
      && grid.num() == 1
      && grid.exists(3)
      && grid[3].mm[1][2] == 7
      && plain.num() == 1
      && plain.exists(4)
      && plain[4][2] == 6;
  end
endmodule
"#;

#[test]
fn struct_array_member_leaf_write_materializes_assoc_entry() {
    let result = simulate(DESIGN, 100).expect("simulation failed");
    let ok = result
        .get_signal("ok")
        .or_else(|| result.get_signal("tb.ok"))
        .expect("signal `ok` not found")
        .to_u64()
        .unwrap_or(0);
    assert_eq!(
        ok,
        1,
        "writing an array member's element through a new AA key did not create the entry"
    );
}
