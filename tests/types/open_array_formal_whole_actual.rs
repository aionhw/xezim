//! §7.6, §13.5: an open-array input formal (`input real a[]`) receives a copy
//! of its actual, element by element from the left, when the actual is a
//! whole fixed-size array: a module array ascending or descending, or a
//! function's fixed local or array formal passed on. `a.size()` is the
//! element count (§7.12). A write to the formal changes only the copy.
//! §7.2, §13.5: a struct formal passed whole to another function is a copy
//! too. Each result here is the one the leftmost-first copy gives; a
//! reversed copy or a shared one gives another. A struct-returning call
//! assigned whole in a module instance writes every member (§7.2, §10.4).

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

const INSTANCE_SRC: &str = r#"
package q;
  typedef struct { real V; real R; } e_t;
  function automatic e_t mk(input real v, input real r);
    return '{V: v, R: r};
  endfunction
  function automatic e_t twice(input e_t a);
    return mk(2.0 * a.V, 2.0 * a.R);
  endfunction
endpackage
module leaf_cell(input bit t);
  import q::*;
  e_t x, y, z;
  int before_nba, after_nba;
  always @(t) begin
    x = mk(3.0, 5.0);
    y = twice(x);
    z <= twice(y);
    before_nba = $rtoi(z.V);
    #1 after_nba = $rtoi(z.V * 100.0 + z.R);
  end
endmodule
module tb;
  bit t = 0;
  leaf_cell u0(.t(t));
  int xv, yv, yr;
  initial begin
    #1 t = 1;
    #5 xv = $rtoi(u0.x.V * 100.0 + u0.x.R);
    yv = $rtoi(u0.y.V);
    yr = $rtoi(u0.y.R);
  end
endmodule
"#;

/// §7.2, §10.4.1, §10.4.2: in a module instance, whose struct variables
/// have member signals but no container, a struct-returning call assigned
/// whole writes every member, blocking or nonblocking.
#[test]
fn instance_struct_assigned_from_call() {
    let sim = simulate(INSTANCE_SRC, 20).expect("simulate failed");
    assert_eq!(i(&sim, "xv"), 305, "x = mk(3, 5)");
    assert_eq!(i(&sim, "yv"), 6, "y = twice(x): V");
    assert_eq!(i(&sim, "yr"), 10, "y = twice(x): R");
    assert_eq!(i(&sim, "u0.before_nba"), 0, "z <= ... lands after the block");
    assert_eq!(i(&sim, "u0.after_nba"), 1220, "z = twice(y)");
}
