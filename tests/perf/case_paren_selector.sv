// §12.5, §11.6.1: a parenthesized operation as a case selector is sized
// with the items. See case_paren_selector.rs.
package cps_pkg;
  typedef struct packed {
    logic [3:0] u;
    logic [2:0] k;
  } e_t;
  typedef e_t [2:0] a_t;
  // '1 fills the 32 bits of the item `1`, so the shift never yields 1.
  function automatic logic [7:0] fill_shift(logic [1:0] k);
    case (('1 << k))
      1: return 8'd1;
      default: return 8'd2;
    endcase
  endfunction
  // A 4-bit sum compared against a 5-bit item carries into bit 4.
  function automatic logic [7:0] carry(logic [3:0] x);
    case ((x + 4'd1))
      5'd16: return 8'd16;
      5'd0: return 8'd99;
      default: return 8'd3;
    endcase
  endfunction
  function automatic logic [7:0] elem_carry(a_t a, int i);
    case ((a[i].u + 4'd1))
      5'd16: return 8'd16;
      5'd0: return 8'd99;
      default: return 8'd3;
    endcase
  endfunction
  function automatic logic [7:0] elem_fill(a_t a, int i);
    case (('1 << a[i].k[1:0]))
      1: return 8'd1;
      default: return 8'd2;
    endcase
  endfunction
endpackage

module cps_check;
  import cps_pkg::*;
  logic clk = 0;
  logic [1:0] k;
  logic [3:0] x;
  a_t a;
  int i;
  logic [7:0] r0, r1, r2, r3, r4;
  always @(posedge clk) begin
    r0 <= fill_shift(k);
    r1 <= carry(x);
    r2 <= elem_carry(a, i);
    r3 <= elem_fill(a, i);
    case ((x + 4'd1))
      5'd16: r4 <= 8'd16;
      5'd0: r4 <= 8'd99;
      default: r4 <= 8'd3;
    endcase
  end
  initial begin
    for (int n = 0; n < 6; n++) begin
      k = 2'(n);
      x = (n % 2) ? 4'hf : 4'(n);
      i = n % 3;
      a = 21'h1f_ffff ^ (21'h05_3a1 * n);
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("n%0d: %0d %0d %0d %0d %0d", n, r0, r1, r2, r3, r4);
    end
    $display("CASE_PAREN_SELECTOR_DONE");
    $finish;
  end
endmodule
