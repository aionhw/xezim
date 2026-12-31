// §7.2.1, §23.9: members of a packed structure that are named like a constant
// declared elsewhere: ENU and SEL like enum labels of another module, PKE and
// PKI like labels of a package's enum, PAR and IDX like parameters of another
// module. FREE and ANY have names of their own. A member is looked up in its
// structure's type only, so none of the constants is ever a candidate.
package pk;
  typedef enum logic [2:0] {PK0, PKI, PKE} lab_t;
endpackage

module other #(parameter PAR = 0, parameter IDX = 1) (output logic y);
  typedef enum logic [2:0] {NONE, SEL, ENU} e_t;
  e_t e = ENU;
  pk::lab_t l = pk::PKE;
  assign y = e == ENU && l == pk::PKE;
endmodule

// A register file: a write reaches only the register that its strobe names.
module regs (input logic clk, rst, wr, input logic [2:0] adr, input logic [7:0] d,
             output logic [3:0][7:0] r, output logic [1:0][3:0] a, output logic [7:0] rd);
  typedef struct packed { logic ENU; logic PKE; logic PAR; logic [1:0] SEL; logic FREE; } strobe_t;
  strobe_t s;
  logic [3:0][7:0] n;
  logic [1:0][3:0] na;
  always_comb begin
    s.ENU = adr == 0;
    s.PKE = adr == 1;
    s.PAR = adr == 2;
    s.FREE = adr == 3;
    for (int i = 0; i < 2; i++) s.SEL[i] = adr == 4 && d[0] == i;
  end
  always_comb begin
    n = r;
    na = a;
    if (s.ENU && wr) n[0] = d;
    if (s.PKE && wr) n[1] = d;
    if (s.PAR && wr) n[2] = d;
    if (s.FREE && wr) n[3] = d;
    for (int i = 0; i < 2; i++) if (s.SEL[i] && wr) na[i] = d[7:4];
  end
  always_ff @(posedge clk)
    if (rst) begin r <= '0; a <= '0; end
    else begin r <= n; a <= na; end
  assign rd = (s.ENU && !wr) ? r[0] : (s.PKE && !wr) ? r[1] : (s.PAR && !wr) ? r[2]
            : (s.FREE && !wr) ? r[3] : 8'hff;
endmodule

// Elements of members, a union and a task. In each output the four bits have
// the same value.
module reads (input logic clk, x, w, output logic [3:0] e, o, u, t);
  typedef struct packed { logic [1:0] SEL, PKI, IDX, ANY; } vec_t;
  typedef struct packed { logic ENU, PKE, PAR, FREE; } bit_t;
  typedef union packed { bit_t b; logic [3:0] PKI; } uni_t;
  vec_t v;  assign v = {4{w, x}};
  bit_t s;  assign s = {4{w}};
  uni_t n;  always_comb n.b = {4{w}};
  task get(output logic [3:0] y); y = {s.ENU, s.PKE, s.PAR, s.FREE}; endtask
  assign e = {v.SEL[1] && x, v.PKI[1] && x, v.IDX[1] && x, v.ANY[1] && x};
  assign o = {s.ENU || x, s.PKE || x, s.PAR || x, s.FREE || x};
  assign u = {n.b.ENU, n.b.PKE, n.b.PAR, n.PKI[0]};
  always @(posedge clk) get(t);
endmodule

module bench;
  logic clk = 0, rst = 1, wr = 0, x = 0, w = 0, y;
  logic [2:0] adr = 0;
  logic [7:0] d = 0, rd;
  logic [3:0][7:0] r;
  logic [1:0][3:0] a;
  logic [3:0] e, o, u, t;
  other u_other (.y);
  regs u_regs (.*);
  reads u_reads (.*);
  initial begin
    #1 clk = 1;
    #1 clk = 0;
    rst = 0;
    for (int i = 0; i < 6; i++) begin
      adr = 3'(i % 5); d = 8'(8'h31 * (i + 1)); wr = 1; x = i[1]; w = i[0];
      #1 clk = 1;
      #1 clk = 0;
      wr = 0;
      #1 $display("T %0d %h %h %h %b %b %b %b", adr, r, a, rd, e, o, u, t);
    end
    $display("T done %b", y);
    $finish;
  end
endmodule

module top;
  bench u_bench ();
endmodule
