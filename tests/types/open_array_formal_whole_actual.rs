//! §7.6, §13.5: an open-array input formal (`input real a[]`) receives a copy
//! of its actual, element by element from the left, when the actual is a
//! whole fixed-size array: a module array ascending or descending, or a
//! function's fixed local or array formal passed on. `a.size()` is the
//! element count (§7.12). A write to the formal changes only the copy.
//! §7.2, §13.5: a struct formal passed whole to another function is a copy
//! too. Each result here is the one the leftmost-first copy gives; a
//! reversed copy or a shared one gives another.

use xezim::simulate;

fn i(sim: &xezim::compiler::Simulator, n: &str) -> i64 {
    let v = sim
        .get_signal(n)
        .or_else(|| sim.get_signal(&format!("tb.{n}")))
        .unwrap_or_else(|| panic!("signal not found: {n}"))
        .to_u64()
        .unwrap_or_else(|| panic!("{n} not u64-able (x/z?)"));
    v as u32 as i32 as i64
}

const SRC: &str = r#"
package p;
  typedef struct { real V; real R; } e_t;
  function automatic real first_last(input real a[]);
    return a[0] * 10.0 + a[a.size() - 1];
  endfunction
  function automatic real pass_on(input real a[]);
    return first_last(a) * 10.0 + a.size();
  endfunction
  function automatic real via_local();
    real loc [3:0];
    loc = '{4.0, 5.0, 6.0, 7.0};
    return pass_on(loc);
  endfunction
  function automatic real copy_in(input real a[]);
    a[0] = 100.0;
    return a[0] + a[1];
  endfunction
  function automatic real bump(input e_t e);
    e.V = e.V + 1.0;
    return e.V * e.R;
  endfunction
  function automatic real whole(input e_t e);
    real s;
    s = bump(e);
    return s + e.V;
  endfunction
endpackage
module tb;
  import p::*;
  real up [0:2] = '{1.0, 2.0, 3.0};
  real dn [2:0] = '{1.0, 2.0, 3.0};
  e_t es = '{V: 2.0, R: 3.0};
  int r_up, r_dn, r_pass, r_local, r_copy, up0, r_whole, es_v;
  bit t = 0;
  always @(t) begin : blk
    r_up = $rtoi(first_last(up));
    r_dn = $rtoi(first_last(dn));
    r_pass = $rtoi(pass_on(dn));
    r_local = $rtoi(via_local());
    r_copy = $rtoi(copy_in(up));
    up0 = $rtoi(up[0]);
    r_whole = $rtoi(whole(es));
    es_v = $rtoi(es.V);
  end
  initial #1 t = 1;
endmodule
"#;

/// Module arrays, both directions, and a formal passed on.
#[test]
fn module_array_actual_copies_from_the_left() {
    let sim = simulate(SRC, 10).expect("simulate failed");
    assert_eq!(i(&sim, "r_up"), 13, "ascending array");
    assert_eq!(i(&sim, "r_dn"), 13, "descending array: a[0] is dn[2]");
    assert_eq!(i(&sim, "r_pass"), 133, "formal passed on, with size()");
}

/// A function's descending fixed local passed to an open-array formal.
#[test]
fn local_array_actual_copies_from_the_left() {
    let sim = simulate(SRC, 10).expect("simulate failed");
    assert_eq!(i(&sim, "r_local"), 474, "descending local: a[0] is loc[3]");
}

/// Writes to an array formal or a struct formal change only the copy.
#[test]
fn formals_are_copies() {
    let sim = simulate(SRC, 10).expect("simulate failed");
    assert_eq!(i(&sim, "r_copy"), 102);
    assert_eq!(i(&sim, "up0"), 1, "caller's array unchanged");
    assert_eq!(i(&sim, "r_whole"), 11, "callee's struct copy only");
    assert_eq!(i(&sim, "es_v"), 2, "caller's struct unchanged");
}
