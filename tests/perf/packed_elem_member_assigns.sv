package pk;
  typedef struct packed { logic [3:0] id; logic signed [4:0] sv; } b_t;
  typedef struct packed { logic rdy; b_t b; logic [7:0] d; } rsp_t;
  typedef struct packed { logic [15:0] addr; logic signed neg; logic signed [4:0] off; } aw_t;
  typedef struct packed { aw_t aw; logic valid; logic [2:0] op; } req_t;
  typedef struct packed { bit [3:0] lo; struct packed { bit signed [3:0] v; bit t; } n; } two_t;
  typedef enum logic [2:0] { NOP, LD, ST, AMO_LR, AMO_SC, AMO_MAX, FENCE } op_e;
  typedef struct packed { logic [7:0] q; logic qe; } fld_t;
  typedef struct packed { fld_t [1:0] filt; struct packed { fld_t lo; logic [3:0] hi; } ctl; } hw_t;
  function automatic logic is_amo(op_e op);
    case (op) inside
      [AMO_LR : AMO_MAX]: begin
        return 1'b1;
      end
      default: return 1'b0;
    endcase
  endfunction
endpackage

// one lane: the parent connects members of elements of its arrays to these ports
module lane (input logic [15:0] addr, input logic v, input logic [2:0] op, output logic rdy, output pk::b_t b, output logic amo);
  logic [2:0] rs;  // hides nothing: the parent's `rs` is another variable
  assign rs = ~op;
  assign rdy = v ^ addr[0];
  assign b = '{id: addr[7:4], sv: 5'(rs)};
  assign amo = pk::is_amo(pk::op_e'(op));
endmodule

module lanes #(parameter int N = 1, parameter int LO = 0) (input pk::req_t [LO+N-1:LO] rq, output pk::rsp_t [LO+N-1:LO] rs, output logic [N-1:0] amo);
  for (genvar i = 0; i < N; i++) begin : g
    lane u (.addr(rq[LO+i].aw.addr), .v(rq[LO+i].valid), .op(rq[LO+i].op), .rdy(rs[LO+i].rdy), .b(rs[LO+i].b), .amo(amo[i]));
    assign rs[LO+i].d = rq[LO+i].aw.addr[15:8] + 8'(rq[LO+i].aw.off);
  end
endmodule

module up (input pk::req_t [0:2] rq, output pk::rsp_t [0:2] rs, output logic [2:0] amo);
  for (genvar i = 0; i < 3; i++) begin : g
    lane u (.addr(rq[i].aw.addr), .v(rq[i].valid), .op(rq[i].op), .rdy(rs[i].rdy), .b(rs[i].b), .amo(amo[i]));
    assign rs[i].d = rq[i].aw.addr[7:0];
  end
endmodule

// a register block: ports drive members of elements of arrays inside a packed struct
module hwreg (input logic [7:0] wd, output logic [7:0] q, output logic qe);
  assign q = wd ^ 8'h0f;
  assign qe = &wd[1:0];
endmodule

module regs (input logic [7:0] wd, output pk::hw_t hw);
  hwreg u_a0 (.wd(wd), .q(hw.filt[0].q), .qe(hw.filt[0].qe));
  hwreg u_a1 (.wd(~wd), .q(hw.filt[1].q), .qe(hw.filt[1].qe));
  hwreg u_c (.wd(wd + 8'd1), .q(hw.ctl.lo.q), .qe(hw.ctl.lo.qe));
  assign hw.ctl.hi = hw.filt[1].q[3:0] + 4'd3;
endmodule

module top;
  import pk::*;
  req_t [0:0] q1; rsp_t [0:0] r1; logic a1;
  req_t [4:2] q3; rsp_t [4:2] r3; logic [2:0] a3;
  req_t [0:2] qu; rsp_t [0:2] ru; logic [2:0] au;
  lanes #(.N(1)) u1 (.rq(q1), .rs(r1), .amo(a1));
  lanes #(.N(3), .LO(2)) u3 (.rq(q3), .rs(r3), .amo(a3));
  up uu (.rq(qu), .rs(ru), .amo(au));
  logic [7:0] wd; hw_t hw;
  regs ur (.wd(wd), .hw(hw));

  // reads of a member of a member: packed and unpacked, by constant and variable
  req_t m [1:3]; two_t [1:0] t2; logic [2:0] k; logic [23:0] w;
  logic [15:0] ra, rb; logic signed [9:0] so; logic lt, le; logic [23:0] mix; logic [3:0] tv; logic signed [7:0] ts; logic [7:0] part; logic [4:0] lo;
  assign ra = q3[k].aw.addr;
  assign rb = m[k].aw.addr;
  assign so = m[2].aw.off + q3[3].aw.off;          // signed: extended by its sign
  assign mix = w + q3[k].aw.off;                   // beside an unsigned operand: with zeros
  assign lt = w < (~q3[2].aw.neg);                 // 24 bits wide before the inversion
  assign le = m[3].aw.neg == q1[0].aw.neg;
  assign tv = t2[k].n.v;
  assign ts = t2[0].n.v;
  assign lo = t2[k].lo + 4'd1;                     // 1 past the end: the array is 2-state
  assign part = q3[k].aw.addr[11:4];

  int seed = 5;
  initial begin
    for (int n = 0; n < 7; n++) begin
      q1 = 25'(n * 32'h0135_79b1 + 7); q3 = 75'({3{32'(n * 32'h0b2d_93c5 + 32'h51)}}); qu = 75'({3{32'(n * 32'h1357_9bdf + 32'h35)}});
      for (int i = 1; i < 4; i++) m[i] = 25'(n * 32'h00ab_cdef + i * 32'h0111_1111);
      t2 = 18'(n * 32'h0001_2f3b + 5); w = 24'(n * 24'h000fff); k = 3'(n); wd = 8'(n * 8'h35);
      if (n == 5) k = 'x;
      #1;
      $display("p%0d: %h %b | %h %b | %h %b | %h", n, r1, a1, r3, a3, ru, au, hw);
      $display("r%0d: %h %h %h %h %b %b %h %h %h %h", n, ra, rb, so, mix, lt, le, tv, ts, part, lo);
    end
    $display("PORT_MEMBER_ASSIGNS_DONE"); $finish;
  end
endmodule
