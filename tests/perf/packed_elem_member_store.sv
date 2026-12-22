// §7.4.1, §7.2.1, §7.4.6, §11.5.1: stores to a member of a selected element
// of a packed array of packed structs (`next[i].cause = v`). See
// packed_elem_member_store.rs.
package pems_pkg;
  typedef struct packed {
    logic [3:0] ver;
    logic [2:0] cause;
    struct packed {
      logic              p;
      logic signed [3:0] q;
    } n;
    logic signed [7:0] w;
  } e_t;
  typedef struct packed {
    bit [2:0] c;
    bit [4:0] v;
  } b_t;
  typedef struct packed {
    logic [2:0] c;
    bit   [1:0] b;
  } m_t;
  localparam logic [2:0] P = 3'd7;
  localparam logic [1:0] PX = 2'bx1;
endpackage

// A child with its own `d` over another range: its stores land in its own
// variable, placed by its own range.
module pems_leaf
  import pems_pkg::*;
(
  input logic   clk,
  input integer ii
);
  e_t [2:1] d;
  always @(posedge clk) begin
    d = {2{20'haaaaa}};
    d[ii+1].cause = 3'd3;
  end
endmodule

// Shapes this lowering leaves to the interpreter: a bit or part of a
// member, and a struct mixing 4-state and 2-state members.
module pems_slow
  import pems_pkg::*;
(
  input logic   clk,
  input integer ii,
  input logic   xz
);
  e_t [1:0] s, sn;
  m_t [1:0] mx;
  always @(posedge clk) begin
    s = {2{20'h55555}};
    mx = {2{5'h0a}};
    sn <= {2{20'h0aaaa}};
    s[ii].cause[1] = 1'b0;
    s[ii].ver[2:1] = 2'b10;
    sn[ii].ver[2:1] <= 2'b01;
    mx[ii].c = 3'd5;
`ifndef VERILATOR
    if (xz) mx[ii].b = 2'bx1;
`endif
  end
endmodule

// A named block's own `sh` hides the module's: the stores go to the block's.
module pems_shadow
  import pems_pkg::*;
(
  input logic   clk,
  input integer ii
);
  e_t [1:0] sh;
  always @(posedge clk) begin : blk
    e_t [1:0] sh;
    sh = {2{20'hfffff}};
    sh[ii].ver = 4'h6;
    blk.sh[ii].cause = 3'd1;
  end
endmodule

module pems_dut
  import pems_pkg::*;
(
  input logic               clk,
  input integer             ii,
  input logic        [63:0] i64,
  input logic signed [ 3:0] s4,
  input logic        [ 2:0] k
);
  e_t [1:0] d;  // descending, blocking
  e_t [0:1] a;  // ascending
  e_t [3:2] o;  // offset
  e_t [1:0] dn;  // nonblocking
  e_t [7:0] w8;  // constant indices
  e_t [1:0] f;  // forced
  e_t [1:0] cm_in, cm_out;  // always_comb
  b_t [1:0] bs, bsn;  // 2-state
  logic xz;
  pems_leaf u_leaf (
      .clk(clk),
      .ii (ii)
  );
  pems_shadow u_sh (
      .clk(clk),
      .ii (ii)
  );
  pems_slow u_slow (
      .clk(clk),
      .ii (ii),
      .xz (xz)
  );

  always_comb begin
    cm_out = cm_in;
    for (int i = 0; i < 2; i++) begin
      cm_out[i].cause = cm_in[i].ver[2:0];
      cm_out[i].n.q = cm_in[i].w[3:0];
    end
  end

  always @(posedge clk) begin
    d = {2{20'h55555}};
    a = {2{20'h55555}};
    o = {2{20'h55555}};
    w8 = '0;
    bs = {2{8'h5a}};
    dn <= {2{20'h0aaaa}};
    bsn <= {2{8'ha5}};
    d[ii].cause = k;
    d[ii].n.q = s4;
    d[ii].w = s4;
    d[i64].ver = 4'hc;
    a[ii].cause = k;
    a[ii].w = s4;
    o[ii+2].cause = k;
    o[ii+2].n.p = 1'b0;
    w8[P+3'd1].cause = 3'd5;
    w8[P+1].cause = 3'd6;
    w8[k].ver = 4'h9;
    w8[3'd2].n.q = -4'sd2;
    f[ii].cause = k;
    bs[ii].c = k;
    dn[ii].cause <= k;
    dn[ii].n.q <= s4;
    dn[ii].w <= s4;
    bsn[ii].v <= 5'h1f;
`ifndef VERILATOR
    w8[PX].cause = 3'd7;
    if (xz) begin
      bs[ii].c = 3'bx1z;
      bsn[ii].v <= 5'bz1x10;
    end
`endif
  end
endmodule

module pems_check;
  logic clk = 0;
  integer ii = 0;
  logic [63:0] i64 = 0;
  logic signed [3:0] s4 = 0;
  logic [2:0] k = 0;
  logic [39:0] d = 40'h0123456789;  // a top-level `d` beside u.d
  pems_dut u (
      .clk(clk),
      .ii (ii),
      .i64(i64),
      .s4 (s4),
      .k  (k)
  );
  task automatic step(input integer t, input integer idx, input logic [63:0] w64,
                      input logic signed [3:0] s, input logic [2:0] kk, input logic x);
    ii = idx;
    i64 = w64;
    s4 = s;
    k = kk;
    u.xz = x;
    u.cm_in = {20'h2a5a5, 20'h15a5a} ^ {40{kk[0]}};
    #1 clk = 1;
    #1 clk = 0;
    #1;
    $display("s%0d: d=%h a=%h o=%h w8=%h", t, u.d, u.a, u.o, u.w8);
    $display("s%0d: dn=%h f=%h sh=%h/%h bs=%h/%h cm=%h", t, u.dn, u.f, u.u_sh.sh, u.u_sh.blk.sh, u.bs,
             u.bsn, u.cm_out);
    $display("s%0d: leaf=%h slow=%h/%h/%h top=%h", t, u.u_leaf.d, u.u_slow.s, u.u_slow.sn,
             u.u_slow.mx, d);
  endtask
  initial begin
    u.f = '0;
    step(0, 0, 64'h1, 4'sd5, 3'd2, 1'b0);
    step(1, 1, 64'h0, -4'sd3, 3'd6, 1'b0);
    force u.f = {2{20'h3c3c3}};
    step(2, 0, 64'h0, 4'sd1, 3'd4, 1'b0);
    release u.f;
    step(3, 1, 64'h1, 4'sd2, 3'd5, 1'b0);
`ifndef VERILATOR
    // Out-of-range and x/z indices: nothing is written (§7.4.6).
    step(4, 2, 64'h1_0000_0001, -4'sd8, 3'd1, 1'b0);
    step(5, -1, 64'hffff_ffff_ffff_ffff, 4'sd7, 3'd7, 1'b0);
    step(6, 'x, 64'hx, -4'sd2, 3'd3, 1'b1);
    // 2-state members given x/z read 0 there (§6.11.2).
    step(7, 0, 64'h8000_0000_0000_0000, 4'sd3, 3'd1, 1'b1);
`endif
    $display("PACKED_ELEM_MEMBER_STORE_DONE");
    $finish;
  end
endmodule
