`timescale 1ns / 1ps
`ifndef SVTEST_DEFS_SVH
`define SVTEST_DEFS_SVH
`define SVTEST_INIT \
int failures = 0;
`define SVTEST_CHECK(expr, msg) \
if (!(expr)) begin \
  failures++; \
  $display("FAIL: %s at time %0t ps", msg, $time); \
end
`define SVTEST_PASSFAIL \
if (failures == 0) begin \
  $display("TEST_PASS"); \
end else begin \
  $display("TEST_FAIL count=%0d", failures); \
  $fatal(1); \
end
`endif

// ---------------------------------------------------------------------------
// Array-of-instances port connection geometry ("the goo blender")
//
// Distilled from a proprietary image-filter style testbench failure where a
// 4-lane filter bank instantiated as `blorb_na G[0:3] (.blb_in(cup_in), ...)`
// saw the SAME row of the 2-D actual on every lane, so three of the four lanes
// were driven with lane 3's data and only one row of the 2-D output ever got a
// driver.
//
// Every check below was verified against the reference simulator
// (TEST_PASS).  Under the simulator under test the bug checks fail while the
// control checks pass.
//
// Bug G -- an ARRAY OF INSTANCES whose port actual is a 2-D array never gets
// the per-element (lane -> element) binding of IEEE 1800-2017 23.3.3.2.  The
// whole actual is handed to every element of the instance array instead of the
// one slice that belongs to that element, so:
//
//   * with a PACKED 2-D actual (`goop_t [0:3][0:3]`, i.e. a typedef base type
//     with BOTH dim lists written before the declarator -> 0 unpacked dims)
//     every lane is bound to the SAME slice and the output side collapses all
//     lane drivers onto one slice; the other slices stay undriven.
//   * with an UNPACKED 2-D actual (`goop_t x [0:3][0:3]`) behind a NON-ANSI
//     lane port declaration the binding is lost completely and everything
//     reads back as X.
//
// The type geometry itself is agreed by both simulators ($bits /
// $dimensions / $unpacked_dimensions all match -- see the "geometry" controls),
// so this is purely the array-of-instances connection walk.
//
// Two INDEPENDENT defects produce the symptom; the Q/R/T/U banks at the bottom
// separate them (see the comment there):
//
//   RC1  the packed SHAPE of a typedef-based array is invisible to the slicer
//        (`packed_full_dims_of` has no TypeReference arm), so the slice
//        degenerates to a flat bit-range select `s[32k+31 : 32k]`.  On a
//        multi-dimensional packed array that is an ELEMENT select of the
//        outermost dimension -- for `goop_t [0:3][0:3]` the outermost dim is
//        ascending, so the synthesized `s[31:0]` is a REVERSED part-select
//        that the reference compiler rejects outright (*E,RNGDIR).  The
//        simulator under test evaluates it as 0 for k > 0, so lanes 0..n-2
//        read 0 and drive nothing.  The identical bits spelled
//        `logic [7:0][0:3][0:3]` bind correctly (bank Q) -- the split
//        machinery is sound, only the typedef shape lookup is not.
//
//   RC2  a NON-ANSI formal port list yields no port widths at all
//        (`ai_module_port_widths` / `_names` / `_shapes` all return an empty
//        Vec for `PortList::NonAnsi`), so the formal width defaults to 1 and
//        the `w == p * n` distribution test can never hold.  Banks T and U
//        show this with actuals whose shape is unambiguous.
//
// Trigger:
//   * the instance array is declared `mod NAME [range]` and a port actual is a
//     2-D array whose element type is exactly the formal's type;
//   * the split is never performed, whatever the actual's packed/unpacked
//     flavour, whatever the instance range form ([0:3], [4], [3:0], [1:4]),
//     and whether the actual is a parent PORT or a parent LOCAL;
//   * the shapes that work are an UNPACKED actual behind an ANSI lane port
//     declaration, and a PACKED actual spelled with an explicit
//     `logic [7:0][0:3][0:3]` type (both kept as controls).
//
//   * the same TypeReference blindness is reached through four more doors
//     (banks V..Y, from probes/cousin_sweep3.sv): an ENUM-typedef base
//     (`tag16_t [0:3][0:3]`), a STRUCT-typedef base (`pellet_s_t [0:3][0:3]`),
//     an actual whose UNPACKED dims come from the typedef (`un_arr_t`), and a
//     lane FORMAL whose unpacked dims come from the typedef (`un_row_t`).
//     The matching controls are the inline struct-with-dims spelling (S) and
//     single instances of the typedef'd unpacked shapes (N, Z).
//
// Controls (must keep working): the ANSI + unpacked shape, the ANSI + explicit
// 3-D packed shape, a generate-loop that spells the element index out
// (`G[i](.blb_in(src[i]))`), a plain single instance, parent-side element
// access, and the $bits/$dimensions geometry.
// ---------------------------------------------------------------------------

typedef logic [7:0]       goop_t;   // one pellet
typedef goop_t [0:3][0:3] slab_t;   // 4 rows x 4 pellets, dims all before name
typedef logic [7:0][0:3][0:3] flat_t;  // same 128 bits, dims inside the typedef

// cousin-family bases (probes/cousin_sweep3.sv): the same 128-bit slab
// reached through enum / struct / unpacked typedef spellings
typedef enum logic [7:0] {
  E11=8'h11, E12=8'h12, E13=8'h13, E14=8'h14,
  E21=8'h21, E22=8'h22, E23=8'h23, E24=8'h24,
  E31=8'h31, E32=8'h32, E33=8'h33, E34=8'h34,
  E41=8'h41, E42=8'h42, E43=8'h43, E44=8'h44
} tag16_t;                                  // enum flavour of the pellet
typedef struct packed { logic [7:0] p; } pellet_s_t;  // struct flavour
typedef goop_t un_row_t [0:3];              // one row, unpacked, via typedef
typedef goop_t un_arr_t [0:3][0:3];         // whole slab, unpacked, via typedef

// ---- lane (one blender cup) -------------------------------------------------

// N.B. the port geometry is written four different ways; all four are legal
// and all four mean "four pellets".

// non-ANSI, dims written BEFORE the declarator (packed flavour)
module blorb_na (blb_out, blb_in, plonk, tick, nrb);
  input  wire              tick, nrb, plonk;
  output goop_t [0:3]      blb_out;
  input  wire goop_t [0:3] blb_in;
  goop_t [0:3]             blb_d, blb_q;
  always_comb blb_d = blb_in;
  int k0, k1;
  always @(posedge tick) begin
    if (!nrb) begin
      for (k0 = 0; k0 < 4; k0 = k0 + 1) blb_q[k0] <= 8'h00;
    end else if (plonk) blb_q <= blb_d;
  end
  always_comb blb_out = blb_q;
endmodule

// ANSI, dims written BEFORE the declarator (packed flavour)
module blorb_a (
  input  wire              tick, nrb, plonk,
  output goop_t [0:3]      blb_out,
  input  wire goop_t [0:3] blb_in);
  goop_t [0:3] blb_d, blb_q;
  always_comb blb_d = blb_in;
  int k0, k1;
  always @(posedge tick) begin
    if (!nrb) begin
      for (k0 = 0; k0 < 4; k0 = k0 + 1) blb_q[k0] <= 8'h00;
    end else if (plonk) blb_q <= blb_d;
  end
  always_comb blb_out = blb_q;
endmodule

// non-ANSI, dims written AFTER the declarator (unpacked flavour)
module blorb_nu (blb_out, blb_in, plonk, tick, nrb);
  input  wire            tick, nrb, plonk;
  output goop_t          blb_out [0:3];
  input  wire goop_t     blb_in  [0:3];
  goop_t                 blb_d [0:3], blb_q [0:3];
  always_comb blb_d = blb_in;
  int k0, k1;
  always @(posedge tick) begin
    if (!nrb) begin
      for (k0 = 0; k0 < 4; k0 = k0 + 1) blb_q[k0] <= 8'h00;
    end else if (plonk) blb_q <= blb_d;
  end
  always_comb blb_out = blb_q;
endmodule

// ANSI, dims written AFTER the declarator (unpacked flavour) -- the shape that
// the simulator under test gets RIGHT, kept as a control.
module blorb_au (
  input  wire            tick, nrb, plonk,
  output goop_t          blb_out [0:3],
  input  wire goop_t     blb_in  [0:3]);
  goop_t blb_d [0:3], blb_q [0:3];
  always_comb blb_d = blb_in;
  int k0, k1;
  always @(posedge tick) begin
    if (!nrb) begin
      for (k0 = 0; k0 < 4; k0 = k0 + 1) blb_q[k0] <= 8'h00;
    end else if (plonk) blb_q <= blb_d;
  end
  always_comb blb_out = blb_q;
endmodule

// non-ANSI lane whose formal is a 2-D slab (for the 3-D actual case)
module blorb3_na (blb_out, blb_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     blb_out;
  input  wire goop_t [0:3][0:3] blb_in;
  goop_t [0:3][0:3]            blb_d, blb_q;
  always_comb blb_d = blb_in;
  int k0, k1;
  always @(posedge tick) begin
    if (!nrb) begin
      for (k0 = 0; k0 < 4; k0 = k0 + 1)
        for (k1 = 0; k1 < 4; k1 = k1 + 1) blb_q[k0][k1] <= 8'h00;
    end else if (plonk) blb_q <= blb_d;
  end
  always_comb blb_out = blb_q;
endmodule

// ANSI lane whose formal row is a TYPEDEF'd unpacked type (for squish_Y)
module blorb_ut (
  input  wire            tick, nrb, plonk,
  output un_row_t        blb_out,
  input  wire un_row_t   blb_in);
  un_row_t blb_d, blb_q;
  always_comb blb_d = blb_in;
  int k0;
  always @(posedge tick) begin
    if (!nrb) begin
      for (k0 = 0; k0 < 4; k0 = k0 + 1) blb_q[k0] <= 8'h00;
    end else if (plonk) blb_q <= blb_d;
  end
  always_comb blb_out = blb_q;
endmodule

// ANSI lane with a 2-D unpacked formal (single-instance control for squish_N)
module blorb_u2 (
  input  wire                tick, nrb, plonk,
  output goop_t              blb_out [0:3][0:3],
  input  wire goop_t         blb_in  [0:3][0:3]);
  goop_t blb_d [0:3][0:3], blb_q [0:3][0:3];
  always_comb blb_d = blb_in;
  int k0, k1;
  always @(posedge tick) begin
    if (!nrb) begin
      for (k0 = 0; k0 < 4; k0 = k0 + 1)
        for (k1 = 0; k1 < 4; k1 = k1 + 1) blb_q[k0][k1] <= 8'h00;
    end else if (plonk) blb_q <= blb_d;
  end
  always_comb blb_out = blb_q;
endmodule

// ---- blender banks ----------------------------------------------------------
// Each bank wires ONE 4-row slab through a 4-cup array of instances.  The
// reference simulator splits the 2-D actual across the four cups; the
// simulator under test hands the whole actual to every cup.

// A: non-ANSI lane, packed 2-D actual, [0:3] range  -- the shipped shape
module squish_A (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  blorb_na G[0:3] (.blb_out(glop_out), .blb_in(glop_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// B: same, but the actual is spelled through a fully typedef'd slab
module squish_B (glop_out, glop_in, plonk, tick, nrb);
  input  wire              tick, nrb, plonk;
  output slab_t            glop_out;
  input  wire slab_t       glop_in;
  blorb_na G[0:3] (.blb_out(glop_out), .blb_in(glop_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// C: ANSI lane, packed 2-D actual
module squish_C (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  blorb_a G[0:3] (.blb_out(glop_out), .blb_in(glop_in),
                  .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// D: ANSI lane, typedef'd slab actual
module squish_D (glop_out, glop_in, plonk, tick, nrb);
  input  wire              tick, nrb, plonk;
  output slab_t            glop_out;
  input  wire slab_t       glop_in;
  blorb_a G[0:3] (.blb_out(glop_out), .blb_in(glop_in),
                  .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// E: non-ANSI lane, UNPACKED 2-D actual
module squish_E (glop_out, glop_in, plonk, tick, nrb);
  input  wire            tick, nrb, plonk;
  output goop_t          glop_out [0:3][0:3];
  input  wire goop_t     glop_in  [0:3][0:3];
  blorb_nu G[0:3] (.blb_out(glop_out), .blb_in(glop_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// F: non-ANSI lane, UNPACKED 2-D actual written with a literal element type
module squish_F (glop_out, glop_in, plonk, tick, nrb);
  input  wire             tick, nrb, plonk;
  output logic [7:0]      glop_out [0:3][0:3];
  input  wire logic [7:0] glop_in  [0:3][0:3];
  blorb_nu G[0:3] (.blb_out(glop_out), .blb_in(glop_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// G: packed 2-D actual, instance array in SIZE form
module squish_G (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  blorb_na G[4] (.blb_out(glop_out), .blb_in(glop_in),
                 .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// H: packed 2-D actual, DESCENDING instance range
module squish_H (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  blorb_na G[3:0] (.blb_out(glop_out), .blb_in(glop_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// I: packed 2-D actual, ASCENDING non-zero-based instance range
module squish_I (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  blorb_na G[1:4] (.blb_out(glop_out), .blb_in(glop_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// J: one dimension deeper -- 3-D packed actual, 2-D packed formal
module squish_J (glop_out, glop_in, plonk, tick, nrb);
  input  wire                      tick, nrb, plonk;
  output goop_t [0:3][0:3][0:3]    glop_out;
  input  wire goop_t [0:3][0:3][0:3] glop_in;
  blorb3_na G[0:3] (.blb_out(glop_out), .blb_in(glop_in),
                    .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// O: packed 2-D actual that is a parent LOCAL rather than a parent port
module squish_O (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  goop_t [0:3][0:3]            cup_in, cup_out;
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_na G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// ---- root-cause isolation banks ---------------------------------------------
// The four banks below separate the two independent defects that the banks
// above only show in combination.
//
// RC1 -- the packed SHAPE of a typedef-based array is invisible to the
//        array-of-instances slicer, so it falls back to a flat bit-range
//        select that is an ELEMENT select of the outermost dimension.
//        Q is the control that proves the split machinery itself is fine:
//        the very same 128 bits spelled `logic [7:0][0:3][0:3]` bind
//        correctly, and only the typedef spellings (R, and A..D above) fail.
//
// RC2 -- a NON-ANSI formal port list yields no port widths at all, so the
//        slicer never fires whatever the actual looks like.  T and U isolate
//        that from RC1 by using actuals whose shape is unambiguous.

// Q: ANSI lane + explicit `logic [7:0][0:3][0:3]` actual -- CONTROL, must pass
module squish_Q (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  logic [7:0][0:3][0:3]        cup_in, cup_out;
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_a G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                  .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// R: ANSI lane + `flat_t` actual (dims live INSIDE the typedef).  The actual
//    must be a LOCAL: with `flat_t` as the parent PORT type the reference
//    simulator itself produces X (the actual's element type is then
//    `logic [0:3][0:3]`, not the formal's `goop_t`, so §23.3.3.2 does not
//    apply and there is no golden answer to compare against).
module squish_R (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  flat_t                       cup_in, cup_out;
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_a G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                  .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// T: NON-ANSI lane + explicit `logic [7:0][0:3][0:3]` actual (isolates RC2)
module squish_T (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  logic [7:0][0:3][0:3]        cup_in, cup_out;
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_na G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// U: NON-ANSI lane + plain 128-bit vector actual (isolates RC2, no shape at all)
module squish_U (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  wire [127:0]                 cup_in, cup_out;
  assign cup_in    = glop_in;
  assign glop_out  = cup_out;
  blorb_na G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// ---- cousin families (probes/cousin_sweep3.sv) -------------------------------
// The same TypeReference blindness reached through four more doors.  All four
// round-trip correctly on the reference simulator and lose rows on the
// simulator under test; the S/N/Z controls below them are the matches.
//
//   V  the typedef base is an ENUM    -- `tag16_t [0:3][0:3]` local actual
//   W  the typedef base is a STRUCT   -- `pellet_s_t [0:3][0:3]` local actual
//   X  the actual's UNPACKED dims come from the typedef (`un_arr_t` local)
//   Y  the lane FORMAL's unpacked dims come from the typedef (`un_row_t`)

// V: enum-typedef base with dims after the name (probe bank_V1; RC1 reached
//    through an enum base type -- the inline `enum {...} [0:3][0:3]` body-
//    suffix spelling is rejected by the reference compiler, so the enum base
//    is only reachable through the typedef name)
module squish_V (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  tag16_t [0:3][0:3]           cup_in, cup_out;
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_a G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                  .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// W: struct-typedef base with dims after the name (probe bank_V2; RC1 reached
//    through a struct base type)
module squish_W (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  pellet_s_t [0:3][0:3]        cup_in, cup_out;
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_a G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                  .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// X: the actual's unpacked dims come from the typedef (probe bank_W).  The
//    unpacked split path -- the one squish_K exercises -- is fed by a shape
//    scan that does not resolve a TypeReference, so `un_arr_t` looks
//    shapeless and the whole actual goes to every cup.
module squish_X (glop_out, glop_in, plonk, tick, nrb);
  input  wire            tick, nrb, plonk;
  output goop_t          glop_out [0:3][0:3];
  input  wire goop_t     glop_in  [0:3][0:3];
  un_arr_t               cup_in, cup_out;
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_au G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// Y: the lane FORMAL's unpacked dims come from the typedef (probe bank_X).
//    The formal-side shape lookup does not resolve a TypeReference either, so
//    the `un_row_t` formal looks shapeless and the split is gated off.
module squish_Y (glop_out, glop_in, plonk, tick, nrb);
  input  wire            tick, nrb, plonk;
  output goop_t          glop_out [0:3][0:3];
  input  wire goop_t     glop_in  [0:3][0:3];
  goop_t                 cup_in [0:3][0:3], cup_out [0:3][0:3];
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_ut G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// ---- controls (all must keep working) ---------------------------------------

// K: ANSI lane + UNPACKED actual -- the one array-of-instances shape that the
//    simulator under test binds correctly.
module squish_K (glop_out, glop_in, plonk, tick, nrb);
  input  wire            tick, nrb, plonk;
  output goop_t          glop_out [0:3][0:3];
  input  wire goop_t     glop_in  [0:3][0:3];
  blorb_au G[0:3] (.blb_out(glop_out), .blb_in(glop_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// P: same as K but routed through parent LOCALS
module squish_P (glop_out, glop_in, plonk, tick, nrb);
  input  wire            tick, nrb, plonk;
  output goop_t          glop_out [0:3][0:3];
  input  wire goop_t     glop_in  [0:3][0:3];
  goop_t                 cup_in [0:3][0:3], cup_out [0:3][0:3];
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_au G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                   .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// L: the array-of-instances spelled out as a generate loop -- the workaround
module squish_L (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  genvar gi;
  generate
    for (gi = 0; gi < 4; gi = gi + 1) begin : g_cup
      blorb_na G (.blb_out(glop_out[gi]), .blb_in(glop_in[gi]),
                  .plonk(plonk), .tick(tick), .nrb(nrb));
    end
  endgenerate
endmodule

// M: plain single instance, 1-D actual (no array-of-instances involved)
module squish_M (glop_out, glop_in, plonk, tick, nrb);
  input  wire              tick, nrb, plonk;
  output goop_t [0:3]      glop_out;
  input  wire goop_t [0:3] glop_in;
  blorb_na G (.blb_out(glop_out), .blb_in(glop_in),
              .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// S: inline struct with body-suffix packed dims as the actual -- CONTROL for
//    V/W (the Struct arm of the shape lookup exists, so only the typedef
//    spellings lose the shape).  N.B. $dimensions of this spelling differs
//    between the two simulators (base-dimension counting), so only $bits is
//    checked.
module squish_S (glop_out, glop_in, plonk, tick, nrb);
  input  wire                  tick, nrb, plonk;
  output goop_t [0:3][0:3]     glop_out;
  input  wire goop_t [0:3][0:3] glop_in;
  struct packed { logic [7:0] p; } [0:3][0:3] cup_in, cup_out;
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_a G[0:3] (.blb_out(cup_out), .blb_in(cup_in),
                  .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// N: single instance, `un_arr_t` local against a 2-D unpacked formal --
//    CONTROL for X (the typedef'd unpacked declaration elaborates and binds
//    fine when no array-of-instances split is needed)
module squish_N (glop_out, glop_in, plonk, tick, nrb);
  input  wire            tick, nrb, plonk;
  output goop_t          glop_out [0:3][0:3];
  input  wire goop_t     glop_in  [0:3][0:3];
  un_arr_t               cup_in, cup_out;
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_u2 G (.blb_out(cup_out), .blb_in(cup_in),
              .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// Z: single instance, typedef'd unpacked row formal -- CONTROL for Y
module squish_Z (glop_out, glop_in, plonk, tick, nrb);
  input  wire            tick, nrb, plonk;
  output goop_t          glop_out [0:3];
  input  wire goop_t     glop_in  [0:3];
  goop_t                 cup_in [0:3], cup_out [0:3];
  always_comb cup_in   = glop_in;
  always_comb glop_out = cup_out;
  blorb_ut G (.blb_out(cup_out), .blb_in(cup_in),
              .plonk(plonk), .tick(tick), .nrb(nrb));
endmodule

// ---- testbench --------------------------------------------------------------
// row-tagged pattern: row r holds 8'h10*(r+1)+1 .. 8'h10*(r+1)+4
`define RT_CHECK(dut, tag) \
  n = 0; \
  for (rr = 0; rr < 4; rr = rr + 1) \
    for (cc = 0; cc < 4; cc = cc + 1) begin \
      goo = 8'h10 * (rr + 1) + (cc + 1); \
      if (dut[rr][cc] !== goo) n = n + 1; \
    end \
  `SVTEST_CHECK(n == 0, tag)

module tb;
  logic tick = 1'b0, nrb = 1'b0, plonk = 1'b0;
  always #5 tick = ~tick;

  // one pair of arrays per declaration flavour, so the parent port type is
  // always written exactly the way the bank writes it
  goop_t [0:3][0:3]      srcA, dstA, srcC, dstC, srcG, dstG,
                         srcH, dstH, srcI, dstI, srcO, dstO, srcL, dstL,
                         srcQ, dstQ, srcT, dstT, srcU, dstU, srcR, dstR,
                         srcV, dstV, srcW, dstW, srcS, dstS;
  slab_t                 srcB, dstB, srcD, dstD;
  goop_t                 srcE [0:3][0:3], dstE [0:3][0:3],
                         srcK [0:3][0:3], dstK [0:3][0:3],
                         srcP [0:3][0:3], dstP [0:3][0:3],
                         srcX [0:3][0:3], dstX [0:3][0:3],
                         srcY [0:3][0:3], dstY [0:3][0:3],
                         srcN [0:3][0:3], dstN [0:3][0:3];
  logic [7:0]            srcF [0:3][0:3], dstF [0:3][0:3];
  goop_t [0:3][0:3][0:3] srcJ, dstJ;
  goop_t [0:3]           srcM, dstM;
  goop_t                 srcZ [0:3], dstZ [0:3];

  squish_A uA (.glop_out(dstA), .glop_in(srcA), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_B uB (.glop_out(dstB), .glop_in(srcB), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_C uC (.glop_out(dstC), .glop_in(srcC), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_D uD (.glop_out(dstD), .glop_in(srcD), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_E uE (.glop_out(dstE), .glop_in(srcE), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_F uF (.glop_out(dstF), .glop_in(srcF), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_G uG (.glop_out(dstG), .glop_in(srcG), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_H uH (.glop_out(dstH), .glop_in(srcH), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_I uI (.glop_out(dstI), .glop_in(srcI), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_J uJ (.glop_out(dstJ), .glop_in(srcJ), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_O uO (.glop_out(dstO), .glop_in(srcO), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_K uK (.glop_out(dstK), .glop_in(srcK), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_P uP (.glop_out(dstP), .glop_in(srcP), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_L uL (.glop_out(dstL), .glop_in(srcL), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_M uM (.glop_out(dstM), .glop_in(srcM), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_Q uQ (.glop_out(dstQ), .glop_in(srcQ), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_R uR (.glop_out(dstR), .glop_in(srcR), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_T uT (.glop_out(dstT), .glop_in(srcT), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_U uU (.glop_out(dstU), .glop_in(srcU), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_V uV (.glop_out(dstV), .glop_in(srcV), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_W uW (.glop_out(dstW), .glop_in(srcW), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_X uX (.glop_out(dstX), .glop_in(srcX), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_Y uY (.glop_out(dstY), .glop_in(srcY), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_S uS (.glop_out(dstS), .glop_in(srcS), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_N uN (.glop_out(dstN), .glop_in(srcN), .plonk(plonk), .tick(tick), .nrb(nrb));
  squish_Z uZ (.glop_out(dstZ), .glop_in(srcZ), .plonk(plonk), .tick(tick), .nrb(nrb));

  integer rr, cc, i, j, n;
  goop_t  goo;

  `SVTEST_INIT

  initial begin
    for (rr = 0; rr < 4; rr = rr + 1) begin
      for (cc = 0; cc < 4; cc = cc + 1) begin
        goo = 8'h10 * (rr + 1) + (cc + 1);
        srcA[rr][cc] = goo; srcB[rr][cc] = goo; srcC[rr][cc] = goo;
        srcD[rr][cc] = goo; srcE[rr][cc] = goo; srcF[rr][cc] = goo;
        srcG[rr][cc] = goo; srcH[rr][cc] = goo; srcI[rr][cc] = goo;
        srcK[rr][cc] = goo; srcO[rr][cc] = goo; srcP[rr][cc] = goo;
        srcL[rr][cc] = goo;
        srcQ[rr][cc] = goo; srcR[rr][cc] = goo;
        srcT[rr][cc] = goo; srcU[rr][cc] = goo;
        srcV[rr][cc] = goo; srcW[rr][cc] = goo; srcS[rr][cc] = goo;
        srcX[rr][cc] = goo; srcY[rr][cc] = goo; srcN[rr][cc] = goo;
      end
    end
    for (rr = 0; rr < 4; rr = rr + 1)
      for (i = 0; i < 4; i = i + 1)
        for (j = 0; j < 4; j = j + 1)
          srcJ[rr][i][j] = 8'h01 + (rr * 16) + (i * 4) + j;
    for (cc = 0; cc < 4; cc = cc + 1) begin
      srcM[cc] = 8'hE0 + (cc + 1);
      srcZ[cc] = 8'hE0 + (cc + 1);
    end

    #3 nrb = 1'b1;
    @(posedge tick); plonk = 1'b1;
    @(posedge tick); plonk = 1'b0;
    #1;

    // ---- geometry controls: both simulators agree on the TYPE --------------
    `SVTEST_CHECK($bits(srcA) == 128 && $bits(srcB) == 128,
       "G-ctl: $bits of the 2-D slab actuals (must keep working)")
    `SVTEST_CHECK($unpacked_dimensions(srcA) == 0 && $dimensions(srcA) == 3,
       "G-ctl: packed slab keeps 0 unpacked / 3 total dims (must keep working)")
    `SVTEST_CHECK($unpacked_dimensions(srcE) == 2 && $dimensions(srcE) == 3,
       "G-ctl: unpacked slab keeps 2 unpacked / 3 total dims (must keep working)")
    `SVTEST_CHECK($bits(srcJ) == 512 && $unpacked_dimensions(srcJ) == 0,
       "G-ctl: 3-D actual geometry (must keep working)")

    // ---- parent-side element access control --------------------------------
    n = 0;
    for (rr = 0; rr < 4; rr = rr + 1)
      for (cc = 0; cc < 4; cc = cc + 1) begin
        goo = 8'h10 * (rr + 1) + (cc + 1);
        if (srcA[rr][cc] !== goo || srcE[rr][cc] !== goo || srcB[rr][cc] !== goo)
          n = n + 1;
      end
    `SVTEST_CHECK(n == 0,
       "G-ctl: parent-side element read-back of the seeded slabs (must keep working)")

    // ---- plain single instance control -------------------------------------
    n = 0;
    for (cc = 0; cc < 4; cc = cc + 1)
      if (dstM[cc] !== 8'hE0 + (cc + 1)) n = n + 1;
    `SVTEST_CHECK(n == 0,
       "G-ctl: single (non-array) instance round-trip (must keep working)")

    // ---- control: ANSI lane + unpacked actual ------------------------------
    `RT_CHECK(dstK, "G-ctl: ANSI lane + unpacked actual binds per cup (must keep working)")
    `SVTEST_CHECK(uK.G[2].blb_in[0] === 8'h31 && uK.G[2].blb_in[3] === 8'h34,
       "G-ctl: ANSI lane cup 2 sees row 2 (must keep working)")

    // ---- control: generate loop with explicit element index ----------------
    `SVTEST_CHECK(uL.g_cup[0].G.blb_in[0] === 8'h11 &&
                  uL.g_cup[0].G.blb_in[3] === 8'h14 &&
                  uL.g_cup[2].G.blb_in[0] === 8'h31 &&
                  uL.g_cup[2].G.blb_in[3] === 8'h34,
       "G-ctl: generate-loop cups each see their own row (must keep working)")
    `RT_CHECK(dstL, "G-ctl: generate-loop round-trip (must keep working)")

    // ---- control: ANSI lane + unpacked actual through parent LOCALS --------
    `RT_CHECK(dstP,
       "G-ctl: ANSI lane + unpacked actual through parent LOCALS (must keep working)")

    // ---- controls: cousin-family matches (probes/cousin_sweep3.sv) ---------
    `RT_CHECK(dstS,
       "G-ctl: inline struct-with-dims actual binds per cup (must keep working)")
    `SVTEST_CHECK($bits(uS.cup_in) == 128,
       "G-ctl: $bits of the struct-with-dims local (must keep working)")
    `SVTEST_CHECK($bits(uV.cup_in) == 128 && $dimensions(uV.cup_in) == 3,
       "G-ctl: enum-typedef local geometry (must keep working)")
    `RT_CHECK(dstN,
       "G-ctl: single instance un_arr_t local round-trip (must keep working)")
    n = 0;
    for (cc = 0; cc < 4; cc = cc + 1)
      if (dstZ[cc] !== 8'hE0 + (cc + 1)) n = n + 1;
    `SVTEST_CHECK(n == 0,
       "G-ctl: single instance un_row_t formal round-trip (must keep working)")

    // ---- BUG G: every cup must see its own row, every row must land --------
    `RT_CHECK(dstA, "G: squish_A non-ANSI lane + packed slab actual lost rows")
    `SVTEST_CHECK(uA.G[0].blb_in[0] === 8'h11 && uA.G[0].blb_in[3] === 8'h14,
       "G: squish_A cup 0 was fed row 0")
    `SVTEST_CHECK(uA.G[2].blb_in[0] === 8'h31 && uA.G[2].blb_in[3] === 8'h34,
       "G: squish_A cup 2 was fed row 2, not the shared slice")
    `RT_CHECK(dstB, "G-cousin: typedef'd slab actual (slab_t) lost rows")
    `RT_CHECK(dstC, "G-cousin: ANSI lane + packed slab actual lost rows")
    `SVTEST_CHECK(uC.G[1].blb_in[1] === 8'h22,
       "G-cousin: ANSI lane cup 1 was fed row 1")
    `RT_CHECK(dstD, "G-cousin: ANSI lane + typedef'd slab actual lost rows")
    `RT_CHECK(dstE,
       "G-cousin: non-ANSI lane + UNPACKED slab actual reads back X everywhere")
    `RT_CHECK(dstF,
       "G-cousin: non-ANSI lane + literal-typed UNPACKED slab actual reads back X")
    `RT_CHECK(dstG, "G-cousin: instance array in SIZE form G[4] lost rows")
    `RT_CHECK(dstH, "G-cousin: DESCENDING instance range G[3:0] lost rows")
    `RT_CHECK(dstI, "G-cousin: ASCENDING non-zero-based range G[1:4] lost rows")
    `RT_CHECK(dstO, "G-cousin: packed slab actual held in a parent LOCAL lost rows")

    // ---- root-cause isolation ----------------------------------------------
    // Q is the CONTROL that pins RC1: the identical 128 bits spelled with an
    // explicit `logic [7:0][0:3][0:3]` bind per cup, so the split machinery is
    // sound and only the typedef spellings lose the shape.
    `RT_CHECK(dstQ,
       "G-ctl: ANSI lane + explicit logic [7:0][0:3][0:3] actual binds per cup (must keep working)")
    `SVTEST_CHECK(uQ.G[0].blb_in[0] === 8'h11 && uQ.G[0].blb_in[3] === 8'h14 &&
                  uQ.G[2].blb_in[0] === 8'h31 && uQ.G[2].blb_in[3] === 8'h34,
       "G-ctl: explicit 3-D packed actual cup 0/2 each see their own row (must keep working)")
    // R: same bits, but the dimensions live inside the typedef -> shape lost.
    `RT_CHECK(dstR,
       "G-cousin: flat_t typedef actual (dims inside the typedef) lost rows")
    // T/U: the lane's port list is non-ANSI, so no formal width is known at all.
    `RT_CHECK(dstT,
       "G-cousin: non-ANSI lane + explicit 3-D packed actual lost rows")
    `RT_CHECK(dstU,
       "G-cousin: non-ANSI lane + plain 128-bit vector actual lost rows")

    // ---- cousin families (probes/cousin_sweep3.sv) -------------------------
    `RT_CHECK(dstV, "G-cousin: enum-typedef actual (tag16_t [0:3][0:3]) lost rows")
    `RT_CHECK(dstW, "G-cousin: struct-typedef actual (pellet_s_t [0:3][0:3]) lost rows")
    `RT_CHECK(dstX, "G-cousin: typedef'd unpacked actual (un_arr_t) lost rows")
    `RT_CHECK(dstY, "G-cousin: typedef'd unpacked formal (un_row_t) lost rows")

    n = 0;
    for (rr = 0; rr < 4; rr = rr + 1)
      for (i = 0; i < 4; i = i + 1)
        for (j = 0; j < 4; j = j + 1)
          if (dstJ[rr][i][j] !== 8'h01 + (rr * 16) + (i * 4) + j) n = n + 1;
    `SVTEST_CHECK(n == 0, "G-cousin: 3-D actual / 2-D formal lost whole slabs")

    `SVTEST_PASSFAIL
    $finish;
  end
endmodule

