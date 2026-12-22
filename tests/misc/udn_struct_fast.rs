//! §6.6.7, §7.2, §10.9.2: struct nettypes resolved and driven on the fast
//! paths keep the values (and, for an impure resolver, the call count) they
//! had on the general paths.
//!
//! Three things changed underneath these designs:
//!  * a procedural write to one member of a module-scope unpacked struct,
//!    and `s = '{...}` to one of `real` members, store by signal id;
//!  * the per-member resolver assigns of a struct nettype net are coalesced
//!    into one compiled call when the resolver compiles (so is pure);
//!  * a pure resolver whose members each depend only on the same member of
//!    the drivers is left one assign per member, each pruned to its inputs.
//!
//! Every expected value below is what the general paths produced before
//! those changes, and is checked by hand where it is arithmetic.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 1_000_000)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R ") || l.starts_with("RES "))
        .collect()
}

/// A field-sum resolver: each result member is the sum of that member.
const PKG: &str = r#"
package p;
  typedef struct { real g; real j; } gj_t;
  function automatic gj_t res(input gj_t drivers[]);
    gj_t t;
    t.g = 0.0;
    t.j = 0.0;
    foreach (drivers[k]) begin
      t.g += drivers[k].g;
      t.j += drivers[k].j;
    end
    return t;
  endfunction
  nettype gj_t gjnet with res;
  function automatic real resolve_sum(input real drivers[]);
    real total;
    total = 0.0;
    foreach (drivers[k]) total += drivers[k];
    return total;
  endfunction
  nettype real rsum with resolve_sum;
endpackage
import p::*;
"#;

/// §6.6.7: nets with no, one and four drivers, re-resolved as single
/// members and whole drivers change.
#[test]
fn struct_net_zero_one_and_four_drivers() {
    let src = format!(
        "{PKG}{}",
        r#"
module top;
  gj_t a, b, c, d;
  gjnet n0, n1, n4;
  assign n1 = a;
  assign n4 = a;
  assign n4 = b;
  assign n4 = c;
  assign n4 = d;
  initial begin
    a = '{g: 1.0, j: 10.0};
    b = '{g: 2.0, j: 20.0};
    c = '{g: 3.0, j: 30.0};
    d = '{g: 4.0, j: 40.0};
    #1 $display("R %g %g %g %g %g %g", n0.g, n0.j, n1.g, n1.j, n4.g, n4.j);
    a.j = 11.0;
    #1 $display("R %g %g %g %g %g %g", n0.g, n0.j, n1.g, n1.j, n4.g, n4.j);
    c.g = 0.5;
    #1 $display("R %g %g %g %g %g %g", n0.g, n0.j, n1.g, n1.j, n4.g, n4.j);
    d = '{g: 0.0, j: -40.0};
    #1 $display("R %g %g %g %g %g %g", n0.g, n0.j, n1.g, n1.j, n4.g, n4.j);
  end
endmodule
"#
    );
    assert_eq!(
        lines(&src),
        [
            "R 0 0 1 10 10 100",
            "R 0 0 1 11 10 101",
            "R 0 0 1 11 7.5 101",
            "R 0 0 1 11 3.5 21",
        ]
    );
}

/// §6.6.7: a resolver with a side effect is not compiled, so its members
/// are not coalesced or split: it is called exactly as often as before,
/// once per member assign per update, and prints each time.
#[test]
fn impure_resolver_call_count_is_unchanged() {
    let src = r#"
package q;
  int calls = 0;
  typedef struct { real g; real j; } gj_t;
  function automatic gj_t res_cnt(input gj_t drivers[]);
    gj_t t;
    calls++;
    t.g = 0.0;
    t.j = 0.0;
    foreach (drivers[k]) begin t.g += drivers[k].g; t.j += drivers[k].j; end
    return t;
  endfunction
  nettype gj_t cnet with res_cnt;
  function automatic gj_t res_disp(input gj_t drivers[]);
    gj_t t;
    $display("RES %0d", drivers.size());
    t.g = 0.0;
    t.j = 0.0;
    foreach (drivers[k]) begin t.g += drivers[k].g; t.j += drivers[k].j; end
    return t;
  endfunction
  nettype gj_t dnet with res_disp;
endpackage
module top;
  import q::*;
  gj_t a, b;
  cnet n;
  dnet m;
  assign n = a;
  assign n = b;
  assign m = a;
  assign m = b;
  initial begin
    a.g = 1.0; a.j = 2.0; b.g = 3.0; b.j = 4.0;
    #1 $display("R %0d %g %g %g %g", calls, n.g, n.j, m.g, m.j);
    a.j = 5.0;
    #1 $display("R %0d %g %g %g %g", calls, n.g, n.j, m.g, m.j);
    b = '{g: 7.0, j: 8.0};
    #1 $display("R %0d %g %g %g %g", calls, n.g, n.j, m.g, m.j);
  end
endmodule
"#;
    assert_eq!(
        lines(src),
        [
            "RES 2",
            "RES 2",
            "R 2 4 6 4 6",
            "RES 2",
            "RES 2",
            "R 4 4 9 4 9",
            "RES 2",
            "RES 2",
            "R 6 8 13 8 13",
        ]
    );
}

/// §6.6.7: a struct net and a pair of scalar summing nets, driven with the
/// same values, hold the same values at every step.
#[test]
fn struct_net_matches_scalar_pair() {
    let src = format!(
        "{PKG}{}",
        r#"
module top;
  gj_t s0, s1, s2;
  real g0, g1, g2, j0, j1, j2;
  gjnet n;
  rsum ng, nj;
  assign n = s0;
  assign n = s1;
  assign n = s2;
  assign ng = g0;
  assign ng = g1;
  assign ng = g2;
  assign nj = j0;
  assign nj = j1;
  assign nj = j2;
  int k;
  initial begin
    s0 = '{g: 0.5, j: 1.0};  g0 = 0.5; j0 = 1.0;
    s1 = '{g: 1.5, j: -2.0}; g1 = 1.5; j1 = -2.0;
    s2 = '{g: 2.5, j: 0.25}; g2 = 2.5; j2 = 0.25;
    for (k = 0; k < 12; k++) begin
      #1 $display("R %g %g %g %g", n.g, ng, n.j, nj);
      case (k % 4)
        0: begin s0.j = k * 1.5; j0 = k * 1.5; end
        1: begin s1.g = k + 0.25; g1 = k + 0.25; end
        2: begin s2 = '{g: k * 0.5, j: -k}; g2 = k * 0.5; j2 = -k; end
        3: begin s1 = '{j: k, g: 1.0}; j1 = k; g1 = 1.0; end
      endcase
    end
  end
endmodule
"#
    );
    let out = lines(&src);
    assert_eq!(out.len(), 12);
    for l in &out {
        let v: Vec<&str> = l.split_whitespace().collect();
        assert_eq!(v[1], v[2], "g differs: {l}");
        assert_eq!(v[3], v[4], "j differs: {l}");
    }
}

/// §6.6.7: a nettype with no resolution function takes one continuous
/// driver; a second is an error.
#[test]
fn unresolved_struct_nettype_rejects_second_driver() {
    let src = r#"
package r;
  typedef struct { real g; real j; } gj_t;
  nettype gj_t plain_t;
endpackage
module top;
  import r::*;
  gj_t a, b;
  plain_t n;
  assign n = a;
  assign n = b;
  initial #1 $display("R %g", n.g);
endmodule
"#;
    let err = match simulate(src, 100) {
        Ok(sim) => panic!("expected a driver error, got {:?}", sim.output),
        Err(e) => e,
    };
    assert!(err.contains("multiple continuous drivers"), "{err}");
}

/// §7.2, §10.9.2: writing members one at a time and writing the whole
/// struct give the same net values.
#[test]
fn field_writes_and_whole_writes_agree() {
    let src = format!(
        "{PKG}{}",
        r#"
module top;
  gj_t f0, f1, w0, w1;
  gjnet nf, nw;
  assign nf = f0;
  assign nf = f1;
  assign nw = w0;
  assign nw = w1;
  int k;
  initial begin
    f0.g = 1.0; f0.j = 2.0; f1.g = 3.0; f1.j = 4.0;
    w0 = '{g: 1.0, j: 2.0};
    w1 = '{3.0, 4.0};
    for (k = 0; k < 6; k++) begin
      #1 $display("R %g %g %g %g", nf.g, nw.g, nf.j, nw.j);
      f0.j = k * 3.0;
      f1.g = 10.0 - k;
      w0 = '{g: w0.g, j: k * 3.0};
      w1 = '{j: w1.j, g: 10.0 - k};
    end
  end
endmodule
"#
    );
    let out = lines(&src);
    assert_eq!(out.len(), 6);
    for l in &out {
        let v: Vec<&str> = l.split_whitespace().collect();
        assert_eq!(v[1], v[2], "g differs: {l}");
        assert_eq!(v[3], v[4], "j differs: {l}");
    }
    // After the k = 4 update: g = 1 + (10 - 4), j = 4 * 3 + 4.
    assert_eq!(out[5], "R 7 7 16 16");
}

/// §10.9.2: every item of `s = '{...}` is evaluated before any member is
/// stored, so an item reading `s` sees its old value.
#[test]
fn whole_struct_write_reads_old_value() {
    let src = format!(
        "{PKG}{}",
        r#"
module top;
  gj_t a, b;
  gjnet n;
  assign n = a;
  assign n = b;
  initial begin
    a = '{g: 1.0, j: 2.0};
    b = '{3.0, 4.0};
    #1 $display("R %g %g %g %g", a.g, a.j, n.g, n.j);
    a = '{g: a.j, j: a.g};
    #1 $display("R %g %g %g %g", a.g, a.j, n.g, n.j);
  end
endmodule
"#
    );
    assert_eq!(lines(&src), ["R 1 2 4 6", "R 2 1 5 5"]);
}

/// §13.3, §13.4: a routine's own struct local of the same name as a
/// module struct is the one its writes reach, by member or whole.
#[test]
fn local_struct_shadows_module_struct() {
    let src = format!(
        "{PKG}{}",
        r#"
module top;
  gj_t d0, d1;
  gjnet n;
  assign n = d0;
  assign n = d1;
  task automatic poke();
    gj_t d0;
    d0.j = 99.0;
    d0 = '{g: 77.0, j: 88.0};
    $display("R local %g %g", d0.g, d0.j);
  endtask
  function automatic real bump(real x);
    gj_t d1;
    d1.g = x;
    d1.j = x * 2.0;
    return d1.g + d1.j;
  endfunction
  initial begin
    d0 = '{g: 1.0, j: 2.0};
    d1 = '{g: 3.0, j: 4.0};
    #1 $display("R %g %g %g %g", d0.g, d0.j, n.g, n.j);
    poke();
    #1 $display("R %g %g %g %g", d0.g, d0.j, n.g, n.j);
    $display("R bump %g", bump(5.0));
    #1 $display("R %g %g %g %g", d1.g, d1.j, n.g, n.j);
    d0.j = 6.0;
    #1 $display("R %g %g %g %g", d0.g, d0.j, n.g, n.j);
  end
endmodule
"#
    );
    assert_eq!(
        lines(&src),
        [
            "R 1 2 4 6",
            "R local 77 88",
            "R 1 2 4 6",
            "R bump 15",
            "R 3 4 4 6",
            "R 1 6 4 10",
        ]
    );
}

/// §6.6.7: a resolver whose result members mix driver members (the
/// piecewise-linear Norton node: `j` is aligned with `dj` and `t_ev`) is
/// resolved whole, and every member tracks each kind of driver change.
#[test]
fn norton_resolver_members_track_drivers() {
    let src = r#"
package s;
  localparam real V_UNBOUNDED = 1e+30;
  typedef struct {
    real g; real j; real dj; real t_ev; real v_lo; real v_hi;
  } norton_t;
  function automatic norton_t resolve_norton(input norton_t drivers[]);
    norton_t tot;
    real t_max, lo_k, hi_k;
    tot.g = 0.0;
    tot.j = 0.0;
    tot.dj = 0.0;
    tot.t_ev = 0.0;
    tot.v_lo = -V_UNBOUNDED;
    tot.v_hi = V_UNBOUNDED;
    if (drivers.size() == 0) return tot;
    t_max = drivers[0].t_ev;
    foreach (drivers[k]) begin
      if (drivers[k].t_ev > t_max) t_max = drivers[k].t_ev;
    end
    tot.t_ev = t_max;
    foreach (drivers[k]) begin
      tot.g  += drivers[k].g;
      tot.j  += drivers[k].j + drivers[k].dj * (t_max - drivers[k].t_ev);
      tot.dj += drivers[k].dj;
      lo_k = drivers[k].v_lo;
      hi_k = drivers[k].v_hi;
      if (lo_k < hi_k) begin
        if (lo_k > tot.v_lo) tot.v_lo = lo_k;
        if (hi_k < tot.v_hi) tot.v_hi = hi_k;
      end
    end
    return tot;
  endfunction
  nettype norton_t norton with resolve_norton;
endpackage
module top;
  import s::*;
  norton_t a, b;
  norton n;
  assign n = a;
  assign n = b;
  task show();
    $display("R %g %g %g %g %g %g", n.g, n.j, n.dj, n.t_ev, n.v_lo, n.v_hi);
  endtask
  initial begin
    a = '{g: 1.0, j: 2.0, dj: 0.5, t_ev: 1.0, v_lo: 0.0, v_hi: 1.0};
    b = '{g: 2.0, j: 3.0, dj: 1.0, t_ev: 3.0, v_lo: 0.5, v_hi: 2.0};
    #1 show();
    b.t_ev = 5.0;
    #1 show();
    a.v_lo = 0.7; a.v_hi = 0.9;
    #1 show();
    b.v_lo = 3.0;
    #1 show();
    a.j = 10.0;
    #1 show();
  end
endmodule
"#;
    // j = 2 + 0.5 * (t_max - 1) + 3 + 1.0 * (t_max - t_b).
    assert_eq!(
        lines(src),
        [
            "R 3 6 1.5 3 0.5 1",
            "R 3 7 1.5 5 0.5 1",
            "R 3 7 1.5 5 0.7 0.9",
            "R 3 7 1.5 5 0.7 0.9",
            "R 3 15 1.5 5 0.7 0.9",
        ]
    );
}
