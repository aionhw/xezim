//! End-to-end checks for type and value resolution across instance boundaries.
//! The elaborated widths and the values read at run time must agree.

use super::check_output::check;

/// Core #716, #719, #759. An exported constant sizes a packed type at
/// elaboration. Additional dimensions on imported types multiply the width.
#[test]
fn exported_constant_and_packed_actuals() {
    check(
        r#"
package defs;
  typedef struct packed { logic [7:0] n; logic [3:0] k; } word_t;
  localparam int N = $countones(word_t'{n:8'h0f, k:4'h1});
  typedef logic [N-1:0] vec_t;
  typedef enum logic [11:0] {EA} e_t;
  class box; vec_t data; int a[N]; endclass
endpackage
package api; import defs::N; export defs::*; endpackage
module width #(parameter type T = int) (input T i, output int type_bits, port_bits);
  assign type_bits = $bits(T);
  assign port_bits = $bits(i);
endmodule
module top;
  import api::*;
  import defs::vec_t;
  import defs::word_t;
  import defs::e_t;
  logic [N-1:0] s;
  defs::box b = new;
  int a, ai, c, ci, d, di;
  width #(e_t [1:0])  x('0, a, ai);
  width #(vec_t [3:0]) y('0, c, ci);
  width #(word_t [2:0]) z('0, d, di);
  initial begin
    #1 $display("%0d %0d %0d %0d", N, $bits(s), $bits(b.data), $size(b.a));
    $display("%0d %0d %0d %0d %0d %0d", a, ai, c, ci, d, di);
  end
endmodule
"#,
        &["5 5 5 5", "24 24 20 20 36 36"],
    );
}

/// Core #720 and #2881. A local cast in a connection uses the enclosing
/// instance's type. The high bit of an unsigned sized enum value stays set.
#[test]
fn instance_casts_and_enum_width() {
    check(
        r#"
module sink(input logic [15:0] i, output logic [15:0] o);
  assign o = i;
endmodule
module sub #(parameter type T = shortint, parameter int N = 1)
    (output logic [15:0] a, b, c);
  localparam type L = logic [3:0];
  localparam int RstVal = 3 + N;
  localparam int Size = $clog2(RstVal + 2);
  typedef enum logic [Size-1:0] {Fetch, Rom, Sba, Dbg, Rst = Size'(RstVal), Last} e_t;
  e_t e = Rst;
  logic [15:0] x = 16'h12b4;
  assign a = T'(x);
  sink s0 (.i(T'(x)), .o(b));
  sink s1 (L'(x), c);
endmodule
module top;
  typedef logic [5:0] T;
  typedef logic [6:0] L;
  logic [15:0] a,b,c,d,e,f;
  sub u(a,b,c);
  sub #(bit [7:0], 5) v(d,e,f);
  initial begin
    #1 $display("%h %h %h / %h %h %h", a,b,c,d,e,f);
    $display("%0d %0d %0d %0d", u.e, u.Last, v.e, v.Last);
  end
endmodule
"#,
        &["12b4 12b4 0004 / 00b4 00b4 0004", "4 5 8 9"],
    );
}

/// #2859, §11.8. Equality and membership both produce unsigned one-bit
/// operands, including inside combinational and clocked procedures.
#[test]
fn membership_beside_signed_data() {
    check(
        r#"
module top;
  logic [3:0] d = 5;
  logic signed [2:0] s = -3;
  logic clk = 0;
  logic [7:0] mask, sum, comb, clocked, eq;
  assign mask = (d inside {5, 7}) ^ s;
  assign sum = (d inside {5, 7}) + s;
  always_comb comb = (d inside {5, 7}) ^ s;
  always_ff @(posedge clk) clocked <= (d inside {5, 7}) ^ s;
  assign eq = (d == 5) ^ s;
  initial repeat (2) begin
    #1 clk = 1;
    #1 $display("%h %h %h %h %h", mask, sum, comb, clocked, eq);
    clk = 0; d = 6;
  end
endmodule
"#,
        &["04 06 04 04 04", "05 05 05 05 05"],
    );
}

/// #2857 and #2930. The child has a colliding name, and its interface port
/// must preserve the ascending labels from the interface typedef.
#[test]
fn parent_member_and_ascending_interface_array() {
    check(
        r#"
interface bus;
  typedef struct packed {logic [3:0] a;} st_t;
  typedef st_t [0:3] asc_t;
  asc_t x;
endinterface
module leaf(bus p, input q, input logic [1:0] k, output logic [3:0] o);
  logic a = 0;
  wire w = q;
  assign o = p.x[k];
endmodule
module top;
  struct packed {logic x; logic y;} a = 2;
  bus i();
  logic [1:0] k;
  logic [3:0] o;
  leaf u(i, a.y, k, o);
  initial begin
    i.x = 16'h1234;
    for (int j = 0; j < 4; j++) begin
      k = j; a.y = j[0];
      #1 $display("%h %b %b", o, u.q, u.w);
    end
  end
endmodule
"#,
        &["1 0 0", "2 1 1", "3 0 0", "4 1 1"],
    );
}

/// Core #728, #731. An implicit iteration parameter must be visible in
/// both a continuous assignment and a process (§27.4). Scalar gate inputs
/// broadcast to every instance of the ascending array (§28.3.6).
#[test]
fn generated_constants_and_gate_terminals() {
    check(
        r#"
module top;
  for (genvar g = 0; g < 2; g++) begin : b end
  wire [31:0] p = b[1].g;
  logic i = 1, j = 1;
  wire [1:4] o;
  nand #2 na[1:4](o, i, j);
  initial begin
    #5 $display("%0d %0d %b", p, b[1].g, o);
    j = 0;
    #5 $display("%b", o);
  end
endmodule
"#,
        &["1 1 0000", "1111"],
    );
}
