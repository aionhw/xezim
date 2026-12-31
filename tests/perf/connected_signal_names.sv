// §23.3.3, §23.9: a child reads its input under the name of the signal that
// the parent connects to it. That name is also a constant somewhere else: a
// parameter or an enum label of another module, a package's constant, or a
// label of the compilation unit. None of them is the signal.
typedef enum logic {ua, uz} unit_t;
package pk;
  localparam ka = 0;
  typedef enum logic {la, lz} lab_t;
endpackage

module other #(parameter pa = 0);
  localparam qa = 0;
  typedef enum logic {ea, ez} e_t;
  e_t e = ez;
  pk::lab_t l = pk::lz;
endmodule

module reader (input logic c, x, output logic [7:0] y);
  wire [1:0] v = 2'b10;
  assign y[3:0] = {x, c, c & x, c | x};
  always_comb case (1'b1) c: y[6:4] = 3; default: y[6:4] = 4; endcase
  assign y[7] = v[c];
endmodule

module mid (input logic n, x, output logic [63:0] y, output logic [15:0] z);
  logic pa, qa, ea, ka, la, ua, own;
  assign {pa, qa, ea, ka, la, ua, own} = {7{n}};
  reader u0 (.c(pa), .x, .y(y[7:0]));
  reader u1 (.c(qa), .x, .y(y[15:8]));
  reader u2 (.c(ea), .x, .y(y[23:16]));
  reader u3 (.c(ka), .x, .y(y[31:24]));
  reader u4 (.c(la), .x, .y(y[39:32]));
  reader u5 (.c(ua), .x, .y(y[47:40]));
  reader u6 (.c(own), .x, .y(y[55:48]));
  reader u7 (.c(~pa), .x, .y(y[63:56]));
  reader ur[1:0] (.c({2{ka}}), .x, .y(z));
endmodule

module top;
  logic pa = 0, qa = 0, ka = 0, x = 1;
  logic [23:0] y;
  logic [15:0] w;
  logic [63:0] m;
  logic [15:0] z;
  other ot ();
  reader u0 (.c(pa), .x, .y(y[7:0]));
  reader u1 (.c(qa), .x, .y(y[15:8]));
  reader u2 (.c(ka), .x, .y(y[23:16]));
  reader ur[1:0] (.c({2{pa}}), .x, .y(w));
  mid u_mid (.n(pa), .x, .y(m), .z);
  initial begin
    for (int i = 0; i < 6; i++) begin
      #1 {pa, qa, ka} = {3{i[0]}};
      x = i[1];
      if (i == 5) {pa, qa, ka} = 3'b0x1;
      #1 $display("T %b %b %h %h %h %h", pa, x, y, w, m, z);
    end
    $finish;
  end
endmodule
