// §6.6.1: two continuous assignments, or an assignment and an output port,
// that drive the same bits of a member of an element of a packed array, or of
// an element of a net with two packed dimensions, or of an element of an
// unpacked array, or that drive one unpacked array as a whole. The two always
// drive equal values here, so the net has that value whichever runs last.
// One target of each pair in module `paths` is named through a generate block,
// an array of instances, an array of interfaces or `$root`, or is a streaming
// concatenation. The last is not printed: such a target gets no value yet.
package p;
  typedef struct packed {
    logic [7:0] len;
    logic neg;
  } len_t;
  typedef struct packed {
    len_t aw;
    logic [3:0] b;
  } req_t;
  typedef struct packed {
    len_t [1:0] e;
    logic [2:0] c;
  } hold_t;
  typedef struct packed {
    logic [15:0] vec;
    logic [1:0][7:0] bytes;
  } split_t;
  typedef struct {
    logic [1:0][7:0] v;
    logic [7:0] n[2];
  } record_t;
endpackage

module source (
    input  logic [7:0] i,
    output logic [7:0] o
);
  assign o = i;
endmodule

// Drivers of the elements 1, which are plain vectors, numbered downwards from
// 0, upwards, and downwards from another number. One index is a literal, the
// other a product with an unsigned parameter. The first part of each element
// shares nothing, nor do those of the members of `m[1]`.
module parts
  import p::*;
#(
    parameter int unsigned P = 8
) (
    input logic [15:0] x,
    output wire [15:0] e1[2],
    output wire [0:15] e2[2],
    output wire [27:12] e3[2],
    output wire split_t m[2]
);
  for (genvar g = 0; g < 2; g++) begin : part
    assign e1[1][g*P+:P] = x[g*P+:P];
    assign e2[1][g*P+:P] = x[(1-g)*P+:P];
    assign e3[1][12+g*P+:P] = x[g*P+:P];
    assign m[1].vec[g*P+:P] = x[g*P+:P];
    assign m[1].bytes[g] = x[g*P+:P];
  end
  assign m[1].vec[8] = x[8];
  assign m[1].bytes[1][7:6] = x[15:14];
  assign e1[1][15:14] = x[15:14];
  assign e2[1][14:15] = x[1:0];
  assign e3[1][27:26] = x[15:14];
endmodule

// Drivers of whole elements of unpacked arrays: a member as well, the same
// element, an output port, and part of an element of a memory that is too
// large to have a signal for each element. Then drivers of whole arrays: one
// element as well, and the same array. The last three assignments share
// nothing.
module wholes
  import p::*;
(
    input req_t [3:0] rq,
    input logic [1:0] k,
    input logic [7:0] bytes[2],
    output logic [102:0] all
);
  wire req_t u[3];
  wire [7:0] ue[2], w1[2], w2[2];
  wire [7:0] mem[0:99999];
  assign all = {u[0], u[1], u[2], ue[0], ue[1], mem[5], mem[6], w1[0], w1[1], w2[0], w2[1]};
  assign u[0] = rq[0];
  assign u[0].b = rq[0].b;
  assign u[1] = rq[k];
  assign u[1] = rq[k];
  source u_element (.i(rq[k].aw.len), .o(ue[1]));
  assign ue[1] = rq[k].aw.len;
  assign mem[5] = rq[k].aw.len;
  assign mem[5][3:0] = rq[k].aw.len[3:0];
  assign w1 = bytes;
  assign w1[1] = bytes[1];
  assign w2 = bytes;
  assign w2 = bytes;
  assign u[2] = rq[2];
  assign ue[0] = rq[0].aw.len;
  assign mem[6] = rq[1].aw.len;
endmodule

interface lane_if;
  logic [1:0][7:0] v;
endinterface

module lane (
    input logic [7:0] i,
    output logic [15:0] o
);
  wire [1:0][7:0] v;
  assign v[0] = i;
  assign v[1] = i;
  assign o = v;
endmodule

module paths (
    input logic [7:0] i,
    output logic [79:0] all
);
  for (genvar g = 0; g < 2; g++) begin : block
    wire [1:0][7:0] v;
    assign v[0] = i;
    assign v[1] = i;
  end
  assign block[1].v[1][3:0] = i[3:0];
  lane u_lane[2] (.i(i), .o(all[31:0]));
  assign u_lane[1].v[1][3:0] = i[3:0];
  lane_if u_if[2] ();
  assign u_if[1].v[1] = i;
  assign u_if[1].v[1][3:0] = i[3:0];
  assign u_if[1].v[0] = i;
  wire [1:0][7:0] r;
  assign r[0] = i;
  assign r[1] = i;
  assign $root.top.u_paths.r[1] = i;
  wire [1:0][7:0] s;
  assign {>>{s}} = {i, i};
  assign s[1] = i;
  assign all[79:32] = {block[1].v, u_if[1].v, r};
endmodule

module fill (
    input logic [7:0] i,
    output p::record_t o
);
  assign o.v[0] = i;
  assign o.v[1] = i;
  assign o.n[0] = i;
  assign o.n[1] = i;
endmodule

// Drivers of whole unpacked structures, whose members are signals of their own,
// and of a byte of a member: an output port, and a pattern for an array of
// them. The other byte of `t[1].v` is not printed: such a pattern gives no
// value yet.
module records (
    input logic [7:0] i,
    output logic [23:0] all
);
  p::record_t s[2], t[2];
  fill u_fill[2] (.i(i), .o(s));
  assign s[1].v[1] = i;
  assign t = '{s[0], s[1]};
  assign t[1].v[1] = i;
  assign all = {s[1].v, t[1].v[1]};
endmodule

module top;
  import p::*;
  req_t [3:0] rq;
  logic [1:0] k;

  // A member of a member, twice. Each right side reads one, by an index.
  wire req_t [3:0] w;
  assign w[1].aw.len = rq[k].aw.len;
  assign w[1].aw.len = rq[k].aw.len;
  // The whole element, and bits of its member.
  assign w[2] = rq[0];
  assign w[2].b[1:0] = rq[0].b[1:0];

  // The whole array, and one member.
  wire req_t [1:0] a;
  assign a = {rq[1], rq[2]};
  assign a[0].aw.neg = rq[2].aw.neg;

  // A part of a concatenation.
  wire req_t [1:0] c;
  assign {c[0].b, c[1].b} = {rq[3].b, rq[0].b};
  assign c[1].b = rq[0].b;

  // An output port, and an assignment.
  wire req_t [1:0] t;
  source u_source (.i(rq[k].aw.len), .o(t[1].aw.len));
  assign t[1].aw.len = rq[k].aw.len;

  // The same for a member of an element inside a struct.
  wire hold_t h;
  source u_hold (.i(rq[k].aw.len), .o(h.e[1].len));
  assign h.e[1].len = rq[k].aw.len;

  // An element of a net with two packed dimensions.
  wire [2:0][7:0] v;
  assign v[2] = rq[k].aw.len;
  assign v[2] = rq[k].aw.len;

  // Parts of elements of unpacked arrays.
  logic [15:0] x;
  wire [15:0] e1[2];
  wire [0:15] e2[2];
  wire [27:12] e3[2];
  wire split_t m[2];
  parts u_parts (.*);

  // Whole elements, and whole arrays.
  logic [7:0] bytes[2];
  logic [102:0] all;
  wholes u_wholes (.*);

  // Targets with a path.
  logic [79:0] named;
  paths u_paths (.i(x[7:0]), .all(named));

  // Whole unpacked structures.
  logic [23:0] recorded;
  records u_records (.i(x[7:0]), .all(recorded));

  // One driver for each bit: these share nothing.
  wire req_t [2:0] d;
  assign d[0].aw.len = rq[k].aw.len;
  assign d[0].aw.neg = rq[k].aw.neg;
  assign d[0].b = rq[k].b;
  assign d[1] = rq[1];
  assign d[2].aw = rq[2].aw;
  assign d[2].b = rq[2].b;

  initial begin
    for (int n = 0; n < 4; n++) begin
      k = 2'(n);
      for (int i = 0; i < 4; i++) rq[i] = 13'(1237 * (n + 1) * (i + 3));
      x = 16'(7919 * (n + 5));
      bytes = '{x[7:0], x[15:8]};
      #1;
      $display("s%0d: %h %h | %h %h | %h %h | %h %h | %h | %h", n, w[1].aw.len, w[2], a[0], a[1],
          c[0].b, c[1].b, t[1].aw.len, h.e[1].len, v[2], d);
      $display("x%0d: %h | %h %h %h | %h", n, x, e1[1], e2[1], e3[1], m[1]);
      $display("u%0d: %h", n, all);
      $display("p%0d: %h", n, named);
      $display("r%0d: %h", n, recorded);
    end
    $display("SHARED_ELEMENT_DRIVERS_DONE");
    $finish;
  end
endmodule
