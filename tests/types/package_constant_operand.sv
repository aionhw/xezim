// §11.6.1, §11.8.1, §26.3: a package constant beside a narrower operand gives
// the operation its own width and sign.
package pco_pkg;
  localparam int LIMIT = 7;
  localparam logic [7:0] L8 = 200;
  localparam logic signed [8:0] S9 = -57;
  parameter logic [69:0] W70 = 70'h2f_1234_5678_9abc_def0;
  localparam logic [1:0][5:0] AR = 12'hc35;
  typedef struct packed { logic [7:0] m; logic signed [4:0] s; logic x; } s_t;
  localparam s_t ST = 14'h1a71;
  typedef struct packed { struct packed { logic [6:0] u; logic v; } i; logic [3:0] z; } n_t;
  localparam n_t NS = 12'hb57;
  typedef enum logic [5:0] { EA = 9, EB = 41 } e_t;
  typedef enum { IA = 5, IB = -2 } i_t;
  typedef enum logic signed [5:0] { SB = -9 } se_t;
  localparam real R = 2.5;
endpackage

`define SUMS(a, b) \
  {(a + b) > pco_pkg::LIMIT, (a + b) > pco_pkg::EA, pco_pkg::LIMIT < (a + b), \
   (~a) > pco_pkg::LIMIT, (a << 2) > pco_pkg::EA, (a * b) == pco_pkg::LIMIT + 23, \
   (a - b) > pco_pkg::L8, (a + b) > pco_pkg::ST.x, (a + b) != pco_pkg::NS.z + 4, \
   (a + b) > pco_pkg::IA}
`define SIGNS(s, t) \
  {(s + t) < pco_pkg::LIMIT, (s + t) < pco_pkg::L8, (s + t) < pco_pkg::S9, \
   (s + t) < pco_pkg::W70, (s + t) < pco_pkg::AR, (s + t) < pco_pkg::ST.m, \
   (s + t) < pco_pkg::ST.s, (s + t) < pco_pkg::NS.i.u, (s + t) < pco_pkg::EB, \
   (s + t) < pco_pkg::IA, (s + t) < pco_pkg::IB, (s + t) < pco_pkg::SB, s < pco_pkg::IB, \
   (s + t) < pco_pkg::R}

class pco_class;
  static function logic [9:0] sums(logic [2:0] a, b); return `SUMS(a, b); endfunction
  static function logic [9:0] pick(logic signed [3:0] t, logic c); return $signed(c ? t : pco_pkg::L8); endfunction
  static function logic [13:0] signs(logic signed [3:0] s, t); return `SIGNS(s, t); endfunction
endclass

// A property with a package's name hides it (§8.11, §26.3).
package pco_hidden;
  localparam logic [15:0] um = 5;
  typedef enum logic signed [3:0] { EM = -2 } e_t;
endpackage
class pco_part; logic signed [3:0] um = -3; logic [3:0] EM = 9; endclass
class pco_owner;
  pco_part pco_hidden = new;
  function logic [31:0] pick(logic signed [7:0] a, logic c); return c ? a : pco_hidden.um; endfunction
  function logic less(logic signed [7:0] a); return a < pco_hidden.EM; endfunction
  function logic [31:0] sum(logic signed [7:0] a); return a + pco_hidden.EM; endfunction
endclass

module pco_check;
  pco_owner owner = new;
  logic clk = 0;
  logic [2:0] a = 5, b = 6;
  logic signed [3:0] s = -3, t = -6;
  logic [9:0] cu, fu;
  logic [13:0] cs, fs;
  function automatic logic [9:0] sums(logic [2:0] a, b); return `SUMS(a, b); endfunction
  function automatic logic [13:0] signs(logic signed [3:0] s, t); return `SIGNS(s, t); endfunction
  always_comb begin cu = `SUMS(a, b); cs = `SIGNS(s, t); end
  always @(posedge clk) begin fu <= `SUMS(a, b); fs <= `SIGNS(s, t); end
  initial begin
    #1 clk = 1;
    #1 $display("comb: %b %b", cu, cs);
    $display("clocked: %b %b", fu, fs);
    $display("function: %b %b", sums(a, b), signs(s, t));
    $display("method: %b %b", pco_class::sums(a, b), pco_class::signs(s, t));
    fu = 0; fs = 0;
    for (int i = 0; i < 5000; i++) begin fu = pco_class::sums(a, b); fs = pco_class::signs(s, t); end
    $display("method, 5000 calls: %b %b", fu, fs);
    $display("pick: %b %b", pco_class::pick(-4, 1), pco_class::pick(-4, 0));
    $display("display: %b %b", `SUMS(a, b), `SIGNS(s, t));
    $display("widths: %h %h %h", {a + pco_pkg::L8}, {(s + t) + pco_pkg::L8}, {a, pco_pkg::EB, b});
    case (a + b)
      pco_pkg::EA + 6'd2: $display("case: eleven");
      default: $display("case: default");
    endcase
    $display("property: %h %h %b %h", owner.pick(-3, 1), owner.pick(-3, 0), owner.less(-3), owner.sum(-3));
    $display("PACKAGE_CONSTANT_DONE");
    $finish;
  end
endmodule
