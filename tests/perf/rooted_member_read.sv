// §23.3.3, §7.2.1: members of a packed struct passed as expression port
// actuals and read in the child. See rooted_member_read.rs.
typedef struct packed {
  logic [3:0]        hi;
  logic signed [3:0] lo;
} rmr_inner_t;

typedef struct packed {
  logic [7:0] a;
  rmr_inner_t in;
  logic [7:0] b;
} rmr_s_t;

module rmr_leaf (
  input  logic [7:0]        x,
  input  logic [3:0]        y,
  input  logic signed [3:0] z,
  input  logic [3:0]        w,
  output logic [7:0]        o,
  output logic signed [7:0] e
);
  // The child's own variables of the parent's names: an actual substituted
  // into this body must not read them.
  rmr_s_t s;
  rmr_s_t pa;
  assign s  = '{a: 8'h11, in: '{hi: 4'h2, lo: 4'sh3}, b: 8'h44};
  assign pa = s;
  always_comb o = x ^ {y, w};
  always_comb e = z;
endmodule

module rmr_mid;
  rmr_s_t s;
  rmr_s_t [1:0] pa;
  int idx;
  logic [7:0] o_c, o_k, o_r, o_n;
  logic signed [7:0] e_c, e_k, e_r, e_n;
  logic [15:0] o_a, e_a;
  // Plain and nested members, and a part-select of a member.
  rmr_leaf u_c (.x(s.a), .y(s.in.hi), .z(s.in.lo), .w(s.b[3:0]), .o(o_c), .e(e_c));
  // Members of a packed-array element, by constant and by run-time index.
  rmr_leaf u_k (.x(pa[1].a), .y(pa[0].in.hi), .z(pa[1].in.lo), .w(pa[0].b[7:4]),
                .o(o_k), .e(e_k));
  rmr_leaf u_r (.x(pa[idx].a), .y(pa[idx].in.hi), .z(pa[idx].in.lo), .w(pa[idx].b[3:0]),
                .o(o_r), .e(e_r));
  // An instance array: each instance gets the whole actual.
  rmr_leaf u_a [1:0] (.x(s.b), .y(s.in.hi), .z(s.in.lo), .w(s.a[7:4]), .o(o_a), .e(e_a));
  // A generate scope's own variable of the module's name.
  for (genvar k = 0; k < 2; k++) begin : gs
    rmr_s_t s;
    logic [7:0] o;
    logic signed [7:0] e;
    rmr_leaf u_g (.x(s.a), .y(s.in.hi), .z(s.in.lo), .w(s.b[7:4]), .o(o), .e(e));
  end
endmodule

// A bind instance: its actuals name the target scope's variables.
bind rmr_mid rmr_leaf u_b (.x(s.b), .y(s.in.lo), .z(s.in.hi), .w(s.a[3:0]), .o(o_n), .e(e_n));

module rmr_check;
  // A top-level variable of the instance's variable's name.
  rmr_s_t s;
  rmr_mid u_m ();

  task automatic show(input string tag);
    $display("%s: c=%h/%h k=%h/%h r=%h/%h a=%h/%h g0=%h/%h g1=%h/%h n=%h/%h", tag,
             u_m.o_c, u_m.e_c, u_m.o_k, u_m.e_k, u_m.o_r, u_m.e_r, u_m.o_a, u_m.e_a,
             u_m.gs[0].o, u_m.gs[0].e, u_m.gs[1].o, u_m.gs[1].e, u_m.o_n, u_m.e_n);
  endtask

  initial begin
    s = '1;
    u_m.s = '{a: 8'h12, in: '{hi: 4'h3, lo: -4'sd2}, b: 8'h5a};
    u_m.pa[0] = '{a: 8'h21, in: '{hi: 4'h9, lo: 4'sd5}, b: 8'hc3};
    u_m.pa[1] = '{a: 8'h34, in: '{hi: 4'h6, lo: -4'sd8}, b: 8'h7e};
    u_m.idx = 0;
    u_m.gs[0].s = '{a: 8'h40, in: '{hi: 4'h1, lo: -4'sd1}, b: 8'h80};
    u_m.gs[1].s = '{a: 8'h0c, in: '{hi: 4'hf, lo: 4'sd6}, b: 8'h30};
    #1 show("init");
    // Only the member a child reads.
    u_m.s.a = 8'hf0;
    #1 show("a");
    u_m.s.in.lo = 4'sd7;
    #1 show("lo");
    // The whole struct.
    u_m.s = '{a: 8'h01, in: '{hi: 4'ha, lo: -4'sd5}, b: 8'he7};
    #1 show("whole");
    u_m.s.b = 8'h0f;
    #1 show("b");
    u_m.idx = 1;
    #1 show("idx");
    u_m.pa[1].a = 8'h77;
    u_m.gs[1].s.in.hi = 4'h2;
    #1 show("elem");
    $display("ROOTED_MEMBER_READ_OK");
    $finish;
  end
endmodule
