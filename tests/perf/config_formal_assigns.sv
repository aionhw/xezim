// Calls of functions whose formal is a packed struct with 2-state and 4-state
// members, `&&` and `||` that a constant left operand decides, and a function
// that sizes a mask with $clog2 of a constant.
package pc;
  typedef struct packed {
    int unsigned       n;       // 2-state
    bit                on;
    logic              fp;      // 4-state
    logic [2:0][15:0]  base;
    logic [2:0][15:0]  len;
    bit   [2:0][3:0]   tag;
    logic signed [4:0] off;
  } cfg_t;
  localparam cfg_t C = '{n: 2, on: 1'b1, fp: 1'b0, base: {16'h0, 16'h8000, 16'h1000},
                         len: {16'h0, 16'h0100, 16'h0800}, tag: {4'h3, 4'h6, 4'h9}, off: -5'sd3};
  function automatic logic in_range(logic [15:0] base, logic [15:0] len, logic [15:0] a);
    return (a >= base) && ({1'b0, a} < {1'b0, base} + len);
  endfunction
  function automatic logic inside_regions(cfg_t c, logic [15:0] a);
    logic [2:0] pass;
    if (c.n != 0) begin
      pass = '0;
      for (int unsigned k = 0; k < c.n; k++) pass[k] = in_range(c.base[k], c.len[k], a);
      return |pass;
    end
    return 1'b1;
  endfunction
  // members of each kind of a value with x and z bits: the 2-state ones read them as 0
  function automatic logic [31:0] num(cfg_t c); return c.n; endfunction
  function automatic logic [15:0] mix(cfg_t c, logic [1:0] k); return c.len[k] ^ {c.tag[2], c.on, c.off}; endfunction
  function automatic logic signed [8:0] ext(cfg_t c); return c.off + 5'sd2 + $signed({1'b0, c.tag[1]}); endfunction
  function automatic logic is_fp(logic [2:0] op);
    unique case (op) inside
      3'd1, [3'd4 : 3'd6]: return 1'b1;
      default:             return 1'b0;
    endcase
  endfunction
  function automatic logic [15:0] align(logic [15:0] a);
    return (a >> $clog2(8)) << $clog2(8);
  endfunction
endpackage

module top;
  import pc::*;
  logic [15:0] a; logic [2:0] op; cfg_t v; logic [1:0] k;
  typedef struct packed { logic [15:0] addr; logic en; } req_t;
  req_t [1:0] rq;
  logic r0, r1, f0, f1, f2; logic [31:0] n1; logic [15:0] m0, m1; logic signed [8:0] e0, e1;
  assign r0 = inside_regions(C, a);
  assign r1 = inside_regions(v, a);
  assign n1 = num(v);
  assign m0 = mix(C, k);
  assign m1 = mix(v, k);
  assign e0 = ext(C);
  assign e1 = ext(v);
  assign f0 = C.fp && is_fp(op);
  assign f1 = !C.fp || is_fp(op);
  assign f2 = (C.fp && is_fp(op)) | a[0];
  assign rq[0].addr = align(a);
  assign rq[1].addr = align(~a);
  assign rq[0].en = f0;
  assign rq[1].en = f1;
  initial begin
    for (int t = 0; t < 8; t++) begin
      a = 16'h1000 + 16'(t * 16'h1d03); op = 3'(t); k = 2'(t);
      v = C; v.n = t % 4; v.off = 5'(t * 5); v.base[2] = 16'h2000; v.len[2] = 16'h4000;
      if (t == 3) a = 16'h8045;
      if (t == 5) begin v = 'x; k = 'x; end
      if (t == 6) k = 2'd0;
      #1 $display("c%0d: %b %b %h %h %h %b %b %b%b%b %h %h %b%b", t, r0, r1, n1, m0, m1, e0, e1,
                  f0, f1, f2, rq[0].addr, rq[1].addr, rq[0].en, rq[1].en);
    end
    $display("CONFIG_FORMAL_ASSIGNS_DONE"); $finish;
  end
endmodule
