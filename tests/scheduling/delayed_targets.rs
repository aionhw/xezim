//! §10.3.3, §7.4, §7.2.1, §23.3.2: a delayed continuous assignment to part
//! of an unpacked array element or structure member, here or in an element
//! of an array of instances, updates the bits it names, with a zero delay
//! as with any other, and takes the same values as its undelayed form once
//! the delay has passed. Each design here runs undelayed, with `#0`, updated
//! at once and late (`--late-zero-delays`), and with `#1` (the `DLY` token),
//! and the runs are compared at times when every delay has passed.
use xezim::simulate;

use super::explicit_zero_delay::lines as late_lines;

fn run(src: &str, delay: &str) -> Vec<String> {
    let src = src.replace("DLY", delay);
    let sim = simulate(&src, 1_000).unwrap_or_else(|e| panic!("{e}\n{src}"));
    sim.output.iter().map(|l| l.message.clone()).collect()
}

/// Runs `src` in its forms; the `#1` run leaves out the lines a
/// `$monitor` prints, which come a time step later.
fn same_in_every_form(src: &str) -> Vec<String> {
    let plain = run(src, "");
    assert!(!plain.is_empty(), "no output:\n{src}");
    assert_eq!(
        run(src, "#0"),
        plain,
        "`#0` differs from the undelayed form"
    );
    assert_eq!(
        late_lines(&src.replace("DLY", "#(0, 0)")),
        plain,
        "a late `#(0, 0)` differs from the undelayed form"
    );
    let late =
        |v: Vec<String>| -> Vec<String> { v.into_iter().filter(|l| !l.starts_with('M')).collect() };
    assert_eq!(
        late(run(src, "#1")),
        late(plain.clone()),
        "`#1` differs from the undelayed form"
    );
    plain
}

/// Selects and members of unpacked array elements, multi-dimensional
/// elements, unpacked structures and interface members, also through an
/// array of interfaces, an array of modules and a generate block, an
/// unpacked array member written by an assignment pattern (§10.9.1), and
/// patterns written to elements of an unpacked array of packed structures,
/// which take the element's type (§10.9.2).
#[test]
fn delayed_targets_inside_elements_and_members() {
    let out = same_in_every_form(
        r#"
`timescale 1ns/1ns
interface ifc;
  typedef struct packed { logic [1:0] h; logic [1:0] l; } t;
  logic [3:0] m [2]; t s [2];
endinterface
module hold;
  typedef struct packed { logic [3:0] h; logic [3:0] l; } t;
  logic [7:0] n [2]; t s [2];
endmodule
module top;
  typedef struct packed { logic [3:0] h; logic [3:0] l; } ps_t;
  typedef struct { ps_t p; logic [7:0] m [2]; } us_t;
  logic [7:0] d = 0;
  logic [7:0] n1 [2]; logic [3:0] md [2][2]; ps_t pa [2]; ps_t [1:0] pp;
  us_t ua [2], u; logic [0:7] asc [2]; logic [7:0] ca, cb [2]; real ra [2]; int ia [2];
  ifc i0 ();
  ifc ib [2] ();
  ps_t pk [2], pr [2:1], pg [2];
  hold w [2] ();
  for (genvar j = 0; j < 2; j++) begin : gb
    hold x ();
    assign DLY pg[j] = '{default: d[4:0]};
  end
  assign DLY n1[0][3:0] = d[7:4];
  assign DLY n1[0][7:4] = d[3:0];
  assign DLY n1[1][7-:4] = ~d[3:0];
  assign DLY n1[1][0+:4] = d[5:2];
  assign DLY md[1][0][1:0] = d[1:0];
  assign DLY md[1][0][3:2] = d[3:2];
  assign DLY md[0][1] = d[7:4];
  assign DLY pa[0].h = d[3:0];
  assign DLY pa[0].l = d[7:4];
  assign DLY pa[1] = ~d;
  assign DLY pp[1].h = d[6:3];
  assign DLY pp[0] = d;
  assign DLY ua[0].p.h = d[3:0];
  assign DLY ua[0].p.l = ~d[3:0];
  assign DLY ua[0].m[0] = d + 1;
  assign DLY ua[0].m[1][5:0] = d[7:2];
  assign DLY ua[0].m[1][7:6] = d[1:0];
  assign DLY ua[1].p = d;
  assign DLY ua[1].m = '{d, ~d};
  assign DLY u.m = '{default: d ^ 8'h5a};
  assign DLY asc[0][0:3] = d[3:0];
  assign DLY asc[0][4:7] = d[7:4];
  assign DLY {ca[3:0], cb[0][3:0]} = d;
  assign DLY {cb[0][7:4], ca[7:4]} = ~d;
  assign DLY ra[1] = d * 0.5;
  assign DLY ia[0] = d - 3;
  assign DLY i0.m[1][1:0] = d[1:0];
  assign DLY i0.m[1][3:2] = d[3:2];
  assign DLY pk[1] = '{h: d[3:0], l: d[7:4]};
  assign DLY pr[2] = '{l: ~d[3:0], h: d[7:4]};
  assign DLY ib[1].m[1][1:0] = d[1:0];
  assign DLY ib[1].m[1][3:2] = d[3:2];
  assign DLY ib[0].m[0] = d[7:4];
  assign DLY ib[1].s[0].l = d[1:0];
  assign DLY ib[1].s[0].h = d[3:2];
  assign DLY w[1].n[1][3:0] = d[3:0];
  assign DLY w[1].n[1][7:4] = d[7:4];
  assign DLY w[0].s[1].l = ~d[3:0];
  assign DLY gb[1].x.n[0][7:4] = d[3:0];
  initial begin
    for (int k = 0; k < 4; k++) begin
      d = 8'h3c + 8'(k * 71);
      #5 $display("T%0d %h %h | %h %h %h | %h %h | %h %h | %h %h %h %h | %h %h | %h %h | %h %h %h | %0.1f %0d %h",
                  k, n1[0], n1[1], md[1][0], md[0][1], md[0][0], pa[0], pa[1], pp[1], pp[0],
                  ua[0].p, ua[0].m[0], ua[0].m[1], ua[1].p, ua[1].m[0], ua[1].m[1], u.m[0], u.m[1],
                  asc[0], ca, cb[0], ra[1], ia[0], i0.m[1]);
      $display("U%0d %h %h %h %h | %h %h %h | %h %h %h", k, pk[1], pr[2], pg[0], pg[1],
               ib[1].m[1], ib[0].m[0], ib[1].s[0], w[1].n[1], w[0].s[1], gb[1].x.n[0]);
    end
  end
endmodule
"#,
    );
    assert_eq!(out.len(), 8);
    // `d` = 3c: the pattern member holds `{d, ~d}`, the default `d ^ 5a`.
    assert!(out[0].contains("| 3c c3 | 66 66 |"), "{out:?}");
    // The patterns take the members' types: `'{default: d[4:0]}` writes
    // `d[3:0]` to each member.
    assert_eq!(out[1], "U0 c3 33 cc cc | c 3 c | 3c x3 cx", "{out:?}");
}

/// The bits a delayed target names are found without anything outside
/// seeing it: a process waiting on the element, a `$monitor` of it and its
/// change count see the same changes as for the undelayed form. A forced
/// element holds; a wide one is placed bit for bit.
#[test]
fn placing_a_delayed_target_is_not_seen_outside() {
    same_in_every_form(
        r#"
`timescale 1ns/1ns
module top;
  logic [7:0] d = 0;
  logic [7:0] n [2]; logic [199:0] wd [2]; logic [7:0] fz [2];
  int c0 = 0, c1 = 0;
  assign DLY n[0][5:2] = d[3:0];
  assign DLY n[1][3:0] = d[7:4];
  assign DLY wd[1][150:91] = {8{d[7:1], d[0]}} >> 4;
  assign DLY fz[1][3:0] = d[3:0];
  always @(n[0]) c0++;
  always @(n[1]) c1++;
  initial $monitor("M %0t %h %h", $time, n[0], n[1]);
  initial begin
    for (int k = 0; k < 4; k++) begin
      d = 8'h17 * 8'(k + 1);
      if (k == 1) force fz[1] = 8'h5a;
      if (k == 3) release fz[1];
      #5 $display("T%0d %0d %0d %h %h %h", k, c0, c1, wd[1][150:91], wd[1][90:80], fz[1]);
    end
  end
endmodule
"#,
    );
}

/// §10.3, §11.5.1, §7.4.6: a delayed target's selects are constant: a
/// constant function call or a genvar places it like a literal, and an x
/// or out-of-range select writes nothing.
#[test]
fn delayed_targets_with_constant_selects() {
    let out = same_in_every_form(
        r#"
`timescale 1ns/1ns
module top;
  localparam logic PX = 1'bx;
  logic [7:0] d = 0;
  logic [7:0] n [2], nx [2], no [2], ng [4];
  function automatic int cf(int k); return k - 2; endfunction
  assign DLY n[cf(3)][3:0] = d[3:0];
  assign DLY nx[PX][3:0] = d[3:0];
  assign DLY no[2][7:4] = d[7:4];
  for (genvar j = 0; j < 4; j++) begin : g
    assign DLY ng[3 - j][2*j +: 2] = d[2*j +: 2];
  end
  initial begin
    for (int k = 0; k < 4; k++) begin
      d = 8'h29 * 8'(k + 1);
      #5 $display("T%0d %h %h %h %h %h %h %h", k, n[1], nx[0], nx[1], no[0], no[1], ng[0], ng[3]);
    end
  end
endmodule
"#,
    );
    assert_eq!(out[0], "T0 x9 xx xx xx xx Xx xX", "{out:?}");
}

/// §11.6.1, §11.8.1: every operand of a constant index takes the width and
/// sign of the whole expression, so `(2'd3 + 2'd1) + 3'd0` selects bit 4 and
/// `(2'd0 - 2'd1) + 4'd1` bit 0, in a bit-select, both kinds of part-select,
/// a range, a vector declared ascending or with an offset, and a primitive's
/// output, with a delay as with none. The bits are Verilator 5.046's.
#[test]
fn delayed_targets_with_constant_selects_of_mixed_widths() {
    let src = r#"
module top;
  logic a = 0;
  wire [7:0] b, c, d, e, f, g, h, i; wire [0:7] j; wire [9:2] k;
  assign DLY b[(2'd3 + 2'd1) + 3'd0] = a;
  assign DLY c[(2'd0 - 2'd1) + 4'd1] = a;
  assign DLY d[(2'd3 + 2'd1) + 3'd0 +: 2] = {a, a};
  assign DLY e[(2'd3 + 2'd1) + 3'd1 -: 2] = {a, a};
  assign DLY f[(2'd3 + 2'd1) + 3'd1 : 2'd3 + 2'd1] = {6{a}};
  assign DLY g[2'd3 + 2'd1] = a;
  assign DLY h[2'sb11 + 4'sd6] = a;
  assign DLY i[2'sb11 + 4'd3] = a;
  assign DLY j[(2'd3 + 2'd1) + 3'd1] = a;
  assign DLY k[(2'd3 + 2'd1) + 3'd1] = a;
  wire [7:0] y;
  buf DLY u (y[(2'd3 + 2'd1) + 3'd0], a);
  initial begin
    #5 a = 1;
    #5 $display("%b %b %b %b %b %b", b, c, d, e, f, g);
    $display("%b %b %b %b %b", h, i, j, k, y);
    $finish;
  end
endmodule
"#;
    let out = same_in_every_form(src);
    assert_eq!(
        out,
        [
            "zzz1zzzz zzzzzzz1 zz11zzzz zz11zzzz zz111111 zzzzzzz1",
            "zz1zzzzz z1zzzzzz zzzzz1zz zzzz1zzz zzz1zzzz",
        ]
    );
    assert_eq!(run(src, "#(0, 0)"), out);
}

/// §10.3: a target's selects are constant expressions; xezim also takes a
/// call of an ordinary function there. A delayed target calls it once or
/// more per update, and no more often than the undelayed form does; a
/// select that is x writes nothing.
#[test]
fn a_call_in_a_delayed_targets_select_runs_once_per_update() {
    let src = r#"
`timescale 1ns/1ns
module top;
  logic [7:0] d = 0; logic [7:0] n [2]; logic [7:0] m [2]; int calls = 0;
  function automatic int f(input int i); calls++; return i; endfunction
  function automatic logic [1:0] gx(input int i); return 2'bx; endfunction
  assign DLY n[f(1)][3:0] = d[3:0];
  assign DLY m[gx(1)][3:0] = d[3:0];
  assign DLY m[0][7:4] = d[7:4];
  initial begin
    #2 d = 8'h5a;
    #3 d = 8'hc3;
    #3 $display("T calls=%0d", calls);
    $display("T n1=%h m=%h/%h", n[1], m[0], m[1]);
  end
endmodule
"#;
    let calls = |out: &[String]| -> u32 {
        out[0]
            .strip_prefix("T calls=")
            .and_then(|c| c.parse().ok())
            .unwrap_or_else(|| panic!("{out:?}"))
    };
    let plain = run(src, "");
    assert_eq!(plain[1], "T n1=x3 m=cx/xx", "{plain:?}");
    for delay in ["#0", "#1"] {
        let out = run(src, delay);
        assert_eq!(out[1], plain[1], "`{delay}`");
        let (n, p) = (calls(&out), calls(&plain));
        assert!((3..=p).contains(&n), "`{delay}`: {n} calls, undelayed {p}");
    }
}

/// §23.3.2, §11.2.1: an element of an array of instances that a constant
/// expression selects (`w[N-1]`, `z[j+1]` for a genvar `j`) holds the
/// target as one a literal selects does.
#[test]
fn delayed_targets_in_instances_selected_by_expressions() {
    let out = same_in_every_form(
        r#"
`timescale 1ns/1ns
interface ifc; logic [7:0] m [2]; endinterface
module hold; logic [7:0] n [2]; logic [7:0] v; endmodule
module top;
  localparam N = 2;
  logic [7:0] d = 0;
  ifc ib [2] ();
  hold w [2] (), z [3] ();
  assign DLY w[N-1].n[1][3:0] = d[3:0];
  assign DLY w[N-1].n[1][7:4] = d[7:4];
  assign DLY w[N-1].n[0] = ~d;
  assign DLY w[N-1].v[3:0] = d[7:4];
  assign DLY ib[N-2].m[1][3:0] = d[3:0];
  for (genvar j = 0; j < 2; j++) begin : g
    assign DLY z[j+1].n[j][5:2] = d[3:0];
  end
  initial begin
    for (int k = 0; k < 4; k++) begin
      d = 8'h3c + 8'(k * 71);
      #5 $display("T%0d %h %h %h | %h | %h %h", k, w[1].n[1], w[1].n[0], w[1].v, ib[0].m[1],
                  z[1].n[0], z[2].n[1]);
    end
  end
endmodule
"#,
    );
    assert_eq!(out[0], "T0 3c c3 x3 | xc | XX XX", "{out:?}");
}

/// §7.4, §10.9.2: a pattern assigned to an element of an array whose
/// unpacked dimension a typedef gives (`typedef p_t arr_t [2];`) takes the
/// element's packed type, here, in an interface and in a generate block.
#[test]
fn delayed_patterns_to_elements_of_typedef_arrays() {
    let out = same_in_every_form(
        r#"
`timescale 1ns/1ns
package tp;
  typedef struct packed { logic [2:0] x; logic [4:0] y; } p_t;
  typedef p_t arr_t [2];
endpackage
interface tif; import tp::*; arr_t t; endinterface
module top;
  import tp::*;
  logic [7:0] d = 0;
  arr_t at; arr_t att [2];
  tif i ();
  if (1) begin : g
    arr_t t;
    assign DLY t[0] = '{x: d[2:0], y: d[4:0]};
  end
  assign DLY at[1] = '{x: d[2:0], y: d[4:0]};
  assign DLY att[1][0] = '{y: d[7:3], x: d[2:0]};
  assign DLY i.t[1] = '{default: d[2:0]};
  initial begin
    for (int k = 0; k < 4; k++) begin
      d = 8'h31 + 8'(k * 71);
      #5 $display("T%0d %h %h %h %h", k, at[1], att[1][0], i.t[1], g.t[0]);
    end
  end
endmodule
"#,
    );
    assert_eq!(out[0], "T0 31 26 21 31", "{out:?}");
}

/// §23.3.2, §7.4: part of an element of a two-dimensional unpacked array,
/// in an element of an array of instances that a constant expression
/// selects, is driven as one a literal selects is, also with zero rise and
/// fall delays.
#[test]
fn delayed_targets_in_two_dimensional_arrays_of_selected_instances() {
    let src = r#"
`timescale 1ns/1ns
module hold; logic [7:0] n [2][3]; endmodule
module top;
  localparam [3:0] N4 = 15; localparam int NI = 15; localparam [1:0] K = 3;
  logic [7:0] d = 0;
  hold a [15:14] (), b [15:14] (), c [15:14] (), i [3:0] ();
  assign DLY a[15].n[1][2][3:0] = d[3:0];
  assign DLY b[N4].n[1][2][3:0] = d[3:0];
  assign DLY c[NI].n[1][2][7:4] = d[7:4];
  assign DLY i[K-1].n[0][1][7:4] = d[3:0];
  initial begin
    for (int k = 0; k < 3; k++) begin
      d = 8'h31 + 8'(k * 71);
      #5 $display("T%0d %h %h %h %h", k, a[15].n[1][2], b[15].n[1][2], c[15].n[1][2],
                  i[2].n[0][1]);
    end
  end
endmodule
"#;
    let out = same_in_every_form(src);
    assert_eq!(
        run(src, "#(0, 0)"),
        out,
        "`#(0, 0)` differs from the undelayed form"
    );
    assert_eq!(out[0], "T0 x1 x1 3x 1x", "{out:?}");
}

/// §10.6.2, §10.3.3: while bits of a net are forced, the updates of its
/// delayed drivers still reach the other bits, and a release gives the
/// forced bits back to the drivers; with `#0`, `#3` and a run-time delay.
#[test]
fn delayed_drivers_reach_the_unforced_bits_of_a_partly_forced_net() {
    let src = r#"
module top;
  logic a = 0, b = 0; logic [3:0] d = 0; int dl = 3; wire [7:0] w;
  assign DLY w[0] = a;
  assign DLY w[7:4] = d;
  assign DLY w[3:1] = {a, b, a};
  initial begin
    #10 force w[0] = 1;
    #10 a = 1;
    #10 $display("T %b", w); d = 5; b = 1;
    #10 $display("T %b", w); a = 0;
    #10 $display("T %b", w); release w[0];
    #10 $display("T %b", w); force w[7:4] = 4'hf;
    #1 a = 1;
    #10 $display("T %b", w); b = 0;
    #10 $display("T %b", w); release w[7:4];
    #10 $display("T %b", w);
    $finish;
  end
endmodule
"#;
    let want = [
        "T 00001011",
        "T 01011111",
        "T 01010101",
        "T 01010100",
        "T 11111111",
        "T 11111011",
        "T 01011011",
    ];
    for delay in ["#0", "#3", "#(dl)"] {
        assert_eq!(run(src, delay), want, "{delay}");
    }
    assert_eq!(late_lines(&src.replace("DLY", "#(0, 0)")), want);
}
