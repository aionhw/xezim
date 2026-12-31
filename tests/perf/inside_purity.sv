// §11.4.13, §12.5.4: a function whose `inside` or `case … inside` members
// are all constants (literals, parameters, enum labels, and in a `case` also
// ranges of them) compiles inline. One with a range in an `inside`, a
// variable, a formal that hides a parameter, an array or a wildcard member
// stays on the interpreter. Its expected lines are Verilator 5.046's.
package pm;
  typedef enum logic [3:0] {MuT = 4'h6, MuF = 4'h9} mu_t;
  function automatic logic mu_invalid(mu_t val);
    return ~(val inside {MuT, MuF});
  endfunction
endpackage
module top;
  typedef enum logic [2:0] {SA = 3'd0, SB = 3'd1, SC = 3'd2, SD = 3'd5, SE = 3'd7} st_t;
  localparam logic [7:0] P1 = 8'h20, P2 = 8'h2f, M = 8'h10;
  localparam logic [7:0] TBL [3] = '{8'h10, 8'h20, 8'h30};
  function automatic logic f_const(logic [7:0] v);
    return v inside {8'h01, 8'h03, 8'h10};
  endfunction
  function automatic logic f_param(logic [7:0] v);
    return v inside {P1, P2, M};
  endfunction
  function automatic logic f_enum(st_t s);
    return s inside {SB, SD, SE};
  endfunction
  function automatic logic f_not(logic [7:0] v);
    return !(v inside {8'h01, 8'h02}) && (v[1:0] inside {2'b11, 2'b10});
  endfunction
  function automatic logic f_signed(bit signed [7:0] v, bit [3:0] u);
    return v inside {8'sd5, 4'hf, 4'sb0110} || u inside {4'd3};
  endfunction
  function automatic logic [1:0] f_case(logic [7:0] v);
    case (v) inside
      8'h00, 8'h0f: return 2'd0;
      M, 8'hf1: return 2'd1;
      8'h55, 8'haa: return 2'd2;
      default: return 2'd3;
    endcase
  endfunction
  function automatic logic g_range(logic [7:0] v);
    return v inside {[8'h20:8'h2f], [8'hf0:$], [$:8'h02]};
  endfunction
  function automatic logic g_var(logic [7:0] v, bit [7:0] w);
    return v inside {w, 8'h44};
  endfunction
  function automatic logic g_shadow(logic [7:0] v, bit [7:0] M);
    return v inside {M};
  endfunction
  function automatic logic g_arr(logic [7:0] v);
    return v inside {TBL, 8'h44};
  endfunction
  function automatic logic g_wild(logic [7:0] v);
    return v inside {8'b1010_??11, 8'b0?0?_0000};
  endfunction
  function automatic logic [1:0] g_case(logic [7:0] v);
    case (v) inside
      [8'h00:8'h0f]: return 2'd0;
      8'h55: return 2'd2;
      default: return 2'd3;
    endcase
  endfunction
  logic clk = 0;
  logic [7:0] v = 0, w = 0;
  logic [3:0] u = 0;
  logic a0, a1, a2, a3, a4, b0, b1, b2, b3, b4, mi, cp;
  logic [1:0] a5, b5, c5, d5;
  assign a0 = f_const(v);
  assign a1 = f_param(v);
  assign a2 = f_enum(st_t'(v[2:0]));
  assign a3 = f_not(v);
  assign a4 = f_signed(v, u);
  assign a5 = f_case(v);
  assign b0 = g_range(v);
  assign b1 = g_var(v, w);
  assign b2 = g_shadow(v, w);
  assign b3 = g_arr(v);
  assign b4 = g_wild(v);
  assign b5 = g_case(v);
  assign mi = pm::mu_invalid(pm::mu_t'(u));
  always_comb begin
    c5 = f_case(v);
    d5 = g_case(v);
  end
  always @(posedge clk) cp <= f_param(v);
  initial begin
    for (int k = 0; k < 40; k++) begin
      v = 8'(k * 37 + (k >> 2) * 101);
      if (k % 9 == 0) v = 8'h01;
      if (k % 9 == 1) v = 8'h10;
      if (k % 9 == 2) v = 8'hab;
      if (k % 9 == 3) v = 8'h2f;
      if (k % 9 == 4) v = 8'hff;
      if (k % 9 == 5) v = 8'hf1;
      if (k % 9 == 6) v = 8'h44;
      if (k % 9 == 7) v = 8'h55;
      w = (k % 3 == 0) ? v : 8'(k);
      u = 4'(k);
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|%0d %h %h %h | %b%b%b%b%b %b | %b%b%b%b%b %b | %b %b %b %b", k, v, w, u,
                  a0, a1, a2, a3, a4, a5, b0, b1, b2, b3, b4, b5, c5, d5, mi, cp);
    end
    $finish;
  end
endmodule
