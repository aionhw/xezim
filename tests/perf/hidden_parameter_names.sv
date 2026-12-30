// §23.9: variables, formals, loop variables, structure members and class
// properties that are named like a parameter of the top module, of a package
// imported with a wildcard (§26.3) or of another instance. Each output reads
// one where a constant would be folded.
package pk;
  parameter FROM_PK = 0;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } cfg_t;
endpackage

module other #(parameter IDX = 3) (input logic [15:0] v, output logic y);
  assign y = v[IDX];
endmodule

module child import pk::*; (input logic clk, x, input logic [2:0] n, input logic [15:0] v,
                            output logic [6:0] c, output logic [8:0] m, output logic [6:0] b,
                            output logic [4:0][3:0] s, output logic [3:0][4:0] ep,
                            output logic [8:0] f);
  typedef struct packed { logic a; logic [3:0] d; } elem_t;
  typedef struct { logic [3:0] hi; logic [3:0] lo; } ucfg_t;
  logic EN;             assign EN = n[0];
  logic FROM_PK;        assign FROM_PK = n[1];
  logic [2:0] SEL;      assign SEL = n;
  logic [2:0] IDX;      always_comb IDX = n + 3'd1;
  logic [3:0] TBL [4];  assign TBL = '{v[3:0], v[7:4], v[11:8], v[15:12]};
  ucfg_t CFG;           assign CFG = '{hi: {1'b0, n}, lo: 4'd1};

  // A left operand that decides `&&` or `||` (§11.4.7).
  function automatic logic both(logic a); return EN && a; endfunction
  assign c[0] = EN && x;
  assign c[1] = !EN || x;
  assign c[2] = FROM_PK && x;
  // §9.2.2.2.1 includes the signals read inside both and in_range.
  always_comb c[3] = both(x);
  always_comb if (EN && x) c[4] = 1; else c[4] = 0;
  always_ff @(posedge clk) c[5] <= EN && x;
  if (1) begin : gen
    logic [1:0] DEPTH;  assign DEPTH = n[1:0];
    assign c[6] = DEPTH && x;
  end

  // Indices, bounds, labels and operands.
  function automatic logic in_range(logic [2:0] a);
    case (a) inside [SEL:3'd5]: return 1; default: return 0; endcase
  endfunction
  assign m[0] = v[SEL];
  assign m[1] = v[SEL + 1];
  assign m[2] = v[IDX];
  assign m[3] = TBL[SEL[1:0]][0];
  assign m[4] = v[CFG.hi];
  always_comb m[5] = in_range(3'd3);
  assign m[6] = $clog2(SEL + 1) == 2;
  assign m[7] = SEL > 2;
  always_comb case (x ? n : 3'd2) SEL: m[8] = 1; default: m[8] = 0; endcase
  always_comb begin b = '0; b[SEL[1:0]] = 1; b[SEL[1:0] + 3 +: 2] = v[1:0]; end
  assign s[0] = v[SEL +: 4];
  assign s[1] = 4'd1 << SEL;
  assign s[2] = SEL ? 4'd5 : 4'd9;
  assign s[3] = 4'(2 ** SEL[1:0]);
  always_comb begin
    s[4] = '0;
    for (int WIDE = 0; WIDE < 4; WIDE++) s[4][WIDE] = v[WIDE] && x;
  end

  // An element of a target.
  elem_t [3:0] rp;
  always_comb begin rp = '0; rp[SEL[1:0] + 2'd1].d = v[3:0]; rp[SEL[1:0]].a = 1; end
  assign ep = rp;

  // Formals and locals, members of a structure, and properties of a class.
  function automatic logic picked(logic [2:0] SEL, logic [15:0] a); return SEL && a[SEL]; endfunction
  function automatic logic in_cfg(cfg_t CFG, logic [15:0] a); return CFG.lo && a[CFG.hi]; endfunction
  function automatic logic low(logic [15:0] a); logic [1:0] DEPTH; DEPTH = a[1:0]; return DEPTH && a[DEPTH]; endfunction
  class props;
    bit [2:0] SEL;
    bit EN;
    function logic [1:0] read(logic [15:0] a); return {EN && a[0], a[SEL]}; endfunction
  endclass
  struct packed { logic [2:0] SEL; logic EN; } pm;
  struct { logic [2:0] SEL; logic EN; } um;
  props o = new;
  assign pm = {n, x};
  assign um.SEL = n;
  assign um.EN = x;
  assign f[0] = picked(n, v);
  assign f[1] = in_cfg({1'b0, n, 3'd0, x}, v);
  assign f[2] = low(v);
  assign f[4:3] = {pm.EN && v[1], v[pm.SEL]};
  assign f[6:5] = {um.EN && v[1], v[um.SEL]};
  always @(posedge clk) begin o.SEL = n; o.EN = x; f[8:7] = o.read(v); end
endmodule

module top;
  parameter EN = 0, SEL = 0, DEPTH = 0, WIDE = 1;
  parameter [15:0] TBL = 16'h1234;
  parameter pk::cfg_t CFG = 8'h31;
  logic clk = 0, x = 0;
  logic [2:0] n = 0;
  logic [15:0] v = 16'h9a35;
  logic y;
  logic [6:0] b, c; logic [8:0] m; logic [4:0][3:0] s; logic [3:0][4:0] ep; logic [8:0] f;
  other u_other (.v, .y);
  child u_child (.*);
  initial begin
    for (int i = 0; i < 12; i++) begin
      n = 3'(i * 3 + 1); x = i[1]; v = {v[12:0], v[15:13]} + 16'h0301;
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T %0d %b %b %b %h %h %b", n, c, m, b, s, ep, f);
    end
    $display("T done %b %0d", y, EN + SEL + DEPTH + WIDE + TBL[3:0] + CFG.lo);
    $finish;
  end
endmodule
