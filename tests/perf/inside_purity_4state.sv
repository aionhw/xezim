// §11.4.13, §12.5.4: as inside_purity.sv, with x and z bits. An x or z bit
// of the operand that decides the test makes it x; an x or z bit of a
// member matches anything. `all` calls only functions with constant
// members, so it compiles inline; g_wild and g_range stay on the
// interpreter. Each line prints the interpreter's value (`i`, an initial
// block's call) beside the compiled ones; all equal it, and it follows the
// LRM.
package pm;
  typedef enum logic [3:0] {MuT = 4'h6, MuF = 4'h9} mu_t;
  function automatic logic mu_invalid(mu_t val);
    return ~(val inside {MuT, MuF});
  endfunction
endpackage
module top;
  typedef enum logic [2:0] {SA = 3'd0, SB = 3'd1, SC = 3'd2, SD = 3'd5, SE = 3'd7} st_t;
  localparam logic [7:0] P1 = 8'h20, P2 = 8'h2f;
  function automatic logic f_const(logic [7:0] v);
    return v inside {8'h01, 8'h03, 8'h10};
  endfunction
  function automatic logic f_param(logic [7:0] v);
    return v inside {P1, P2};
  endfunction
  function automatic logic f_enum(st_t s);
    return s inside {SB, SD, SE};
  endfunction
  function automatic logic [1:0] f_case(logic [7:0] v);
    case (v) inside
      8'h01, 8'h0f: return 2'd0;
      8'hab, 8'hf1: return 2'd1;
      8'h55, 8'haa: return 2'd2;
      default: return 2'd3;
    endcase
  endfunction
  function automatic logic f_not(logic [7:0] v);
    return !(v inside {8'h01, 8'h02}) && (v[1:0] inside {2'b11, 2'b10});
  endfunction
  function automatic logic g_wild(logic [7:0] v);
    return v inside {8'b1010_??x1, 8'b0z0z_0000};
  endfunction
  function automatic logic g_range(logic [7:0] v);
    return v inside {[8'h20:8'h2f], [8'hf0:$], [$:8'h02]};
  endfunction
  logic clk = 0;
  logic [7:0] v = 0;
  logic [3:0] u = 0;
  logic [6:0] a, b, c, i;
  logic [1:0] ga, gi;
  function automatic logic [6:0] all(logic [7:0] v, logic [3:0] u);
    return {f_const(v), f_param(v), f_enum(st_t'(v[2:0])), f_case(v), f_not(v),
            pm::mu_invalid(pm::mu_t'(u))};
  endfunction
  assign a = all(v, u);
  always_comb b = all(v, u);
  always @(posedge clk) c <= all(v, u);
  assign ga = {g_wild(v), g_range(v)};
  initial begin
    for (int k = 0; k < 24; k++) begin
      v = 8'(k * 37 + (k >> 2) * 101);
      case (k % 8)
        0: v = 8'b1010_1x11;
        1: v = 8'bxxxx_0001;
        2: v = 8'b0000_00z1;
        3: v = 8'b1x00_0000;
        4: v = 8'bz101_0101;
        5: v = 8'b0010_x000;
        default: ;
      endcase
      u = (k % 5 == 0) ? 4'bx110 : (k % 5 == 1) ? 4'b10z1 : 4'(k);
      i = all(v, u);
      gi = {g_wild(v), g_range(v)};
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|%0d %b %b | i=%b %b | %b %b %b %b", k, v, u, i, gi, a, b, c, ga);
    end
    $finish;
  end
endmodule
