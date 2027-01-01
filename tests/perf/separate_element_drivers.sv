// Assignments to elements of arrays that no two of drive the same bit. The
// index is a sum with a member of a structure parameter, a product, or a
// constant of another width than the genvar. `v1` to `v3` are cut into parts
// by a product with an unsigned parameter: their elements are plain vectors,
// numbered downwards from 0, upwards, and downwards from another number. The
// members of the elements of `m` are driven in parts as well. The array port of
// `outer` goes on to a port of `inner`, whose elements are the same nets. The
// signals of `buses` are found under a name with the index in it.
package sep_pkg;
  typedef struct packed {
    int unsigned N;
    bit [3:0] K;
    logic [2:0] L;
  } cfg_t;
  typedef enum logic [2:0] {
    No,
    Br,
    Jp,
    Jr,
    Re
  } cf_t;
  typedef struct packed {
    logic [31:0] instr;
    cf_t cf;
    logic ex;
  } data_t;
  typedef struct packed {
    logic [15:0] vec;
    logic [1:0][7:0] bytes;
    cf_t [1:0] cfs;
  } split_t;
endpackage

module lanes
  import sep_pkg::*;
#(
    parameter cfg_t Cfg = '{N: 2, K: 2, L: 1},
    parameter int unsigned W = 2,
    parameter R = 2,
    parameter int unsigned P = 8
) (
    input logic [Cfg.N-1:0][31:0] a,
    input cf_t [Cfg.N-1:0] c,
    input logic q,
    output data_t [Cfg.N-1:0] o,
    output data_t un[4],
    output logic [1:0][7:0] ub[2],
    output logic [3:0][4:0] r1, r2, r3, r4,
    output logic [15:0] v1[2],
    output logic [0:15] v2[2],
    output logic [27:12] v3[2],
    output split_t [1:0] m
);
  logic [Cfg.N*2-1:0][31:0] instr;
  cf_t [Cfg.N*2-1:0] cf;
  for (genvar i = 0; i < Cfg.N; i++) begin : g
    assign instr[i] = a[i];
    assign instr[i+Cfg.N] = ~a[i];
    assign cf[i] = c[i];
    assign cf[i+Cfg.N] = cf_t'(c[i] ^ 3'd1);
    assign o[i].instr = instr[Cfg.N+i-q];
    assign o[i].cf = cf[Cfg.N+i-q];
    assign o[i].ex = q;
    assign un[i].instr = a[i];
    assign un[i].cf = c[i];
    assign un[i].ex = ~q;
    assign un[i+Cfg.N] = '{instr: ~a[i], cf: c[i], ex: q};
    assign ub[i][0] = a[i][7:0];
    assign ub[i][1] = a[i][15:8];
    assign r1[i*W+0] = a[i][4:0];
    assign r1[i*W+1] = a[i][9:5];
    assign r2[i*R+0] = a[i][4:0];
    assign r2[i*R+1] = a[i][9:5];
    assign r3[i+Cfg.K] = a[i][14:10];
    assign r3[i] = a[i][4:0];
    assign r4[Cfg.L*2+i] = a[i][14:10];
    assign r4[Cfg.L-1+i] = a[i][4:0];
    for (genvar k = 0; k < 2; k++) begin : part
      assign v1[i][k*P+:P] = a[i][k*P+:P];
      assign v2[i][k*P+:P] = a[i][k*P+:P];
      assign v3[i][12+k*P+:P] = a[i][k*P+:P];
      assign m[i].vec[k*P+:P] = a[i][k*P+:P];
      assign m[i].bytes[1-k] = a[i][k*P+:P];
      assign m[i].cfs[k] = c[k];
    end
  end
endmodule

interface bus_if;
  logic [1:0][7:0] data;
  logic [7:0] flags;
endinterface

module inner (
    input logic [7:0] i[2],
    output logic [7:0] o
);
  assign o = i[0] ^ i[1];
endmodule

module outer (
    input logic [7:0] a[2],
    output logic [7:0] o
);
  inner u_inner (.i(a), .o(o));
endmodule

module top;
  import sep_pkg::*;
  logic [1:0][31:0] a;
  cf_t [1:0] c;
  logic q;
  data_t [1:0] o;
  data_t un[4];
  logic [1:0][7:0] ub[2];
  logic [3:0][4:0] r1, r2, r3, r4;
  logic [15:0] v1[2];
  logic [0:15] v2[2];
  logic [27:12] v3[2];
  split_t [1:0] m;
  lanes u (.*);
  logic [7:0] pa[2];
  logic [7:0] po;
  assign pa[0] = a[0][7:0];
  assign pa[1] = a[1][15:8];
  outer u_outer (.a(pa), .o(po));
  bus_if buses[2] ();
  for (genvar i = 0; i < 2; i++) begin : bus
    assign buses[i].data[0] = a[i][7:0];
    assign buses[i].data[1] = a[i][15:8];
    assign buses[i].flags = {8{q}};
  end
  initial begin
    for (int k = 0; k < 4; k++) begin
      a = 64'h0123_4567_89ab_cdef * (3 * k + 1);
      c[0] = cf_t'(k);
      c[1] = cf_t'(4 - k);
      q = k[0];
      #1;
      $display("e%0d: %h | %h %h %h %h | %h %h | %h %h %h %h", k, o, un[0], un[1], un[2], un[3], ub[0],
          ub[1], r1, r2, r3, r4);
      $display("v%0d: %h %h | %h %h | %h %h | %h %h | %h %h %h", k, v1[0], v1[1], v2[0], v2[1], v3[0],
          v3[1], m[0], m[1], po, buses[1].data, buses[0].flags);
    end
    $display("SEPARATE_ELEMENT_DRIVERS_DONE");
    $finish;
  end
endmodule
