//! §6.11.2, §10.3.3, §10.7: a delayed continuous assignment converts its
//! value to the target's type as the undelayed one does. A 2-state target,
//! or a 2-state element or member, takes 0 for an x or z bit; widths, sign
//! extension, real and integer conversion, enum and packed struct targets
//! are the same in every form. Each design runs undelayed, with `#0`,
//! updated at once and late (`--late-zero-delays`), and with `#1` (the `DLY`
//! token), compared once every delay has passed.
use xezim::simulate;

use super::explicit_zero_delay::lines as late_lines;

fn run(src: &str, delay: &str) -> Vec<String> {
    let src = src.replace("DLY", delay);
    let sim = simulate(&src, 1_000).unwrap_or_else(|e| panic!("{e}\n{src}"));
    sim.output.iter().map(|l| l.message.clone()).collect()
}

const CONVERSIONS: &str = r#"
`timescale 1ns/1ns
module top;
  typedef enum logic [1:0] {A, B, C, E} e_t;
  typedef struct packed { logic [3:0] h; logic [3:0] l; } ps_t;
  typedef struct { bit [3:0] m [2]; int k; } u2_t;
  logic [7:0] d8 = 0; logic [3:0] dx = 0; logic signed [3:0] s4 = 0; real r = 0.0; e_t ei = A;
  logic [3:0] n4; logic [11:0] n12;
  assign DLY n4 = d8;
  assign DLY n12 = d8;
  logic [11:0] e12; logic signed [11:0] se12, ss12;
  assign DLY e12 = s4;
  assign DLY se12 = d8;
  assign DLY ss12 = s4 + 4'sd1;
  int ri; logic [7:0] rl; real rr, rs; shortint sh;
  assign DLY ri = r;
  assign DLY rl = r * 2.0;
  assign DLY rr = d8;
  assign DLY rs = s4;
  assign DLY sh = -r;
  e_t et, ee; ps_t ps, pm;
  assign DLY et = e_t'(d8[1:0]);
  assign DLY ee = ei;
  assign DLY ps = d8;
  assign DLY pm.h = dx;
  assign DLY pm.l = ~dx;
  bit [3:0] bw; bit b1; int iw; byte by; bit [7:0] bs; bit signed [7:0] bsg;
  assign DLY bw = dx;
  assign DLY b1 = dx[1];
  assign DLY iw = dx;
  assign DLY by = {dx, dx};
  assign DLY bs[5:2] = dx;
  assign DLY bsg = $signed(dx);
  bit [3:0] ba [2]; int ia [2]; u2_t u2;
  assign DLY ba[1] = dx;
  assign DLY ba[0][2:1] = dx[1:0];
  assign DLY ia[0] = dx;
  assign DLY ia[1] = s4;
  assign DLY u2.m = '{dx, ~dx};
  assign DLY u2.k = dx;
  initial begin
    logic [3:0] xs [6] = '{4'b0000, 4'b10x1, 4'bzzzz, 4'b1x0z, 4'b0110, 4'bxxxx};
    for (int k = 0; k < 6; k++) begin
      d8 = 8'h9c + 8'(k * 23); dx = xs[k]; s4 = 4'(k * 5 - 8); r = k * 1.75 - 3.5; ei = e_t'(k);
      #5 $display("T%0d %h %h | %h %h %h | %0d %h %0.2f %0.2f %0d | %s %s %h %h | %b %b %0d %0d %b %0d | %b %b %0d %0d %b%b %0d",
                  k, n4, n12, e12, se12, ss12, ri, rl, rr, rs, sh, et.name(), ee.name(), ps, pm,
                  bw, b1, iw, by, bs, bsg, ba[1], ba[0], ia[0], ia[1], u2.m[0], u2.m[1], u2.k);
    end
  end
endmodule
"#;

#[test]
fn delayed_assignments_convert_as_undelayed_ones_do() {
    let plain = run(CONVERSIONS, "");
    assert_eq!(plain.len(), 6, "{plain:?}");
    // `dx` = 10x1: every 2-state target reads its x as 0.
    assert!(
        plain[1].contains("| 1001 0 9 -103 00100100 -7 | 1001 0010 9 -3 10010100 9"),
        "{plain:?}"
    );
    assert_eq!(
        run(CONVERSIONS, "#0"),
        plain,
        "`#0` differs from the undelayed form"
    );
    assert_eq!(
        late_lines(&CONVERSIONS.replace("DLY", "#(0, 0)")),
        plain,
        "a late `#(0, 0)` differs from the undelayed form"
    );
    assert_eq!(
        run(CONVERSIONS, "#1"),
        plain,
        "`#1` differs from the undelayed form"
    );
}

/// Selects of one 2-state target with an update pending at another time
/// than theirs (a zero-delay bit beside a `#5` one, a run-time delay that
/// is 0, a concatenation, a packed or unpacked structure member, an array
/// element, a `#2` bit) take 0 for an x or z bit too. (Icarus 13.0 gives
/// the same values without the unpacked structure, which it does not
/// support.)
#[test]
fn selects_with_updates_pending_at_other_times_take_two_state_values() {
    let src = r#"
`timescale 1ns/1ns
module top;
  typedef struct packed { bit h; bit l; } s_t;
  typedef struct { bit [1:0] v; } u_t;
  logic a = 0, b = 0; int dz = 0;
  bit [1:0] y, r, k, c; bit j; s_t s; u_t u; bit [1:0] m [2];
  assign #(0, 0) y[0] = a;
  assign #5 y[1] = b;
  assign #(dz) r[0] = a;
  assign #5 r[1] = b;
  assign #(0, 0) {j, k[0]} = {b, a};
  assign #5 k[1] = b;
  assign #(0, 0) s.l = a;
  assign #5 s.h = b;
  assign #(0, 0) u.v[0] = a;
  assign #5 u.v[1] = b;
  assign #(0, 0) m[1][0] = a;
  assign #5 m[1][1] = b;
  assign #2 c[0] = a;
  assign #5 c[1] = b;
  initial begin
    #20 $display("T0 %b %b %b%b %b %b %b %b", y, r, k, j, s, u.v, m[1], c);
    b = 1;
    #1 a = 1'bx;
    #3 $display("T1 %b %b %b%b %b %b %b %b", y, r, k, j, s, u.v, m[1], c);
    #10 $display("T2 %b %b %b%b %b %b %b %b", y, r, k, j, s, u.v, m[1], c);
    a = 1;
    #3 $display("T3 %b %b %b%b %b %b %b %b", y, r, k, j, s, u.v, m[1], c);
    a = 1'bz; b = 1'bx;
    #3 $display("T4 %b %b %b%b %b %b %b %b", y, r, k, j, s, u.v, m[1], c);
    #9 $display("T5 %b %b %b%b %b %b %b %b", y, r, k, j, s, u.v, m[1], c);
    $finish;
  end
endmodule
"#;
    let want = [
        "T0 00 00 000 00 00 00 00",
        "T1 00 00 001 00 00 00 00",
        "T2 10 10 101 10 10 10 10",
        "T3 11 11 111 11 11 11 11",
        "T4 10 10 100 10 10 10 10",
        "T5 00 00 000 00 00 00 00",
    ];
    assert_eq!(run(src, ""), want);
    assert_eq!(late_lines(src), want);
}
