//! §8.16 / §8.26.5 — `$cast` on null handle variables (C5).
//!
//! Per the strict IEEE 1800-2023.1 §8.16 case-2 reading, casting a cast-compatible
//! superclass down through a null-valued HANDLE VARIABLE (e.g. `$cast(d, bn)` where
//! `Base bn = null;` and `d` is a `Sub`) should FAIL (return 0, leave `d` unchanged);
//! only the literal constant `null` (case 3) succeeds universally.
//!
//! This suite deliberately pins the NON-conformant PERMISSIVE behavior instead:
//! xezim and both commercial reference simulators all treat a null-valued handle
//! variable exactly like the literal `null` — the cast succeeds (return 1) and
//! sets the destination null. xezim therefore aligns byte-for-byte with both
//! reference simulators here, at the cost of a documented divergence from the
//! strict LRM text. (One reference simulator additionally faults when casting a
//! null interface-class handle, so only the class-handle cases are cross-verified
//! against it.)

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100_000)
        .unwrap_or_else(|e| panic!("simulate failed: {e}"))
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

#[test]
fn null_handle_variable_casts_permissively_class_and_interface() {
    let out = lines(
        r#"
module t;
  interface class base_if; pure virtual function int id(); endclass
  interface class ext_if extends base_if; pure virtual function int two(); endclass
  class Base; endclass
  class Sub extends Base implements ext_if;
    virtual function int id(); return 1; endfunction
    virtual function int two(); return 2; endfunction
  endclass
  Base bn = null; Sub keep = new, d = keep;
  base_if ibn = null; ext_if e = keep;
  initial begin
    int ok1 = $cast(d, bn);   // null Base handle -> Sub: reference-permissive = 1, d==null
    int ok2 = $cast(e, ibn);  // null base_if handle -> ext_if: = 1, e==null
    int ok3 = $cast(d, null); // literal null: = 1, d==null
    $display("T|%0d %0d %0d %0d %0d", ok1, d == null, ok2, e == null, ok3);
  end
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|1 1 1 1 1")),
        "permissive null-handle cast broken: {out:?} (expect T|1 1 1 1 1: permissive ok1/ok2/ok3, both destinations null)"
    );
}

#[test]
fn non_null_non_compatible_object_cast_still_fails() {
    // The permissive rule applies ONLY to null-valued handles. A NON-null
    // Base object cast down to a Sub must still FAIL (c3/`keep1` stays the
    // original), matching both references.
    let out = lines(
        r#"
module t;
  class Base; endclass
  class Sub extends Base; endclass
  Base bnon = new;   // a real Base, not a Sub
  Sub keep = new, d = keep;
  initial begin
    int ok = $cast(d, bnon);
    $display("T|%0d %0d", ok, d == keep);
  end
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|0 1")),
        "non-null incompatible object $cast must fail: {out:?} (expect T|0 1, destination unchanged)"
    );
}