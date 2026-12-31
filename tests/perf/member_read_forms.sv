// §7.2.1, §23.9: eighteen ways to read a member of a structure. The members E,
// K, P and L are named like an enum label of another module, a label of a
// package that nobody imports, a parameter and a localparam; N has a name of
// its own. A form is reported when one of the five doesn't have the value that
// all of them are driven to.
package pk; typedef enum logic [1:0] {K0, K} k_t; endpackage
module buffer (input logic i, output logic o); assign o = i; endmodule
module other #(parameter P = 0); localparam L = 0; typedef enum logic {E, E1} e_t; e_t e = E1; endmodule
module dut (input logic k, one, val);
  typedef struct packed { logic E, K, P, L, N; } s_t; typedef struct packed { s_t in; logic x; } n_t; typedef struct { logic E, K, P, L, N; } u_t;
  s_t s; n_t n; s_t [1:0] a; u_t u;
  function automatic logic id(logic i); return i; endfunction
  assign s.E = val; assign n.in.E = val; assign a[1].E = val; assign u.E = val;
  assign s.K = val; assign n.in.K = val; assign a[1].K = val; assign u.K = val;
  assign s.P = val; assign n.in.P = val; assign a[1].P = val; assign u.P = val;
  assign s.L = val; assign n.in.L = val; assign a[1].L = val; assign u.L = val;
  assign s.N = val; assign n.in.N = val; assign a[1].N = val; assign u.N = val;
  if (1) begin : assign_E logic r; assign r = s.E; end
  if (1) begin : assign_K logic r; assign r = s.K; end
  if (1) begin : assign_P logic r; assign r = s.P; end
  if (1) begin : assign_L logic r; assign r = s.L; end
  if (1) begin : assign_N logic r; assign r = s.N; end
  if (1) begin : comb_E logic r; always_comb r = s.E; end
  if (1) begin : comb_K logic r; always_comb r = s.K; end
  if (1) begin : comb_P logic r; always_comb r = s.P; end
  if (1) begin : comb_L logic r; always_comb r = s.L; end
  if (1) begin : comb_N logic r; always_comb r = s.N; end
  if (1) begin : if_E logic r; always_comb if (s.E) r = 1; else r = 0; end
  if (1) begin : if_K logic r; always_comb if (s.K) r = 1; else r = 0; end
  if (1) begin : if_P logic r; always_comb if (s.P) r = 1; else r = 0; end
  if (1) begin : if_L logic r; always_comb if (s.L) r = 1; else r = 0; end
  if (1) begin : if_N logic r; always_comb if (s.N) r = 1; else r = 0; end
  if (1) begin : and_E logic r; assign r = s.E && one; end
  if (1) begin : and_K logic r; assign r = s.K && one; end
  if (1) begin : and_P logic r; assign r = s.P && one; end
  if (1) begin : and_L logic r; assign r = s.L && one; end
  if (1) begin : and_N logic r; assign r = s.N && one; end
  if (1) begin : bitand_E logic r; assign r = s.E & one; end
  if (1) begin : bitand_K logic r; assign r = s.K & one; end
  if (1) begin : bitand_P logic r; assign r = s.P & one; end
  if (1) begin : bitand_L logic r; assign r = s.L & one; end
  if (1) begin : bitand_N logic r; assign r = s.N & one; end
  if (1) begin : eq_E logic r; assign r = s.E == 1'b1; end
  if (1) begin : eq_K logic r; assign r = s.K == 1'b1; end
  if (1) begin : eq_P logic r; assign r = s.P == 1'b1; end
  if (1) begin : eq_L logic r; assign r = s.L == 1'b1; end
  if (1) begin : eq_N logic r; assign r = s.N == 1'b1; end
  if (1) begin : cond_E logic r; assign r = s.E ? 1'b1 : 1'b0; end
  if (1) begin : cond_K logic r; assign r = s.K ? 1'b1 : 1'b0; end
  if (1) begin : cond_P logic r; assign r = s.P ? 1'b1 : 1'b0; end
  if (1) begin : cond_L logic r; assign r = s.L ? 1'b1 : 1'b0; end
  if (1) begin : cond_N logic r; assign r = s.N ? 1'b1 : 1'b0; end
  if (1) begin : case_E logic r; always_comb case (s.E) 1'b1: r = 1; default: r = 0; endcase end
  if (1) begin : case_K logic r; always_comb case (s.K) 1'b1: r = 1; default: r = 0; endcase end
  if (1) begin : case_P logic r; always_comb case (s.P) 1'b1: r = 1; default: r = 0; endcase end
  if (1) begin : case_L logic r; always_comb case (s.L) 1'b1: r = 1; default: r = 0; endcase end
  if (1) begin : case_N logic r; always_comb case (s.N) 1'b1: r = 1; default: r = 0; endcase end
  if (1) begin : item_E logic r; always_comb case (1'b1) s.E: r = 1; default: r = 0; endcase end
  if (1) begin : item_K logic r; always_comb case (1'b1) s.K: r = 1; default: r = 0; endcase end
  if (1) begin : item_P logic r; always_comb case (1'b1) s.P: r = 1; default: r = 0; endcase end
  if (1) begin : item_L logic r; always_comb case (1'b1) s.L: r = 1; default: r = 0; endcase end
  if (1) begin : item_N logic r; always_comb case (1'b1) s.N: r = 1; default: r = 0; endcase end
  if (1) begin : index_E logic r; logic [1:0] v; assign v = 2'b10; assign r = v[s.E]; end
  if (1) begin : index_K logic r; logic [1:0] v; assign v = 2'b10; assign r = v[s.K]; end
  if (1) begin : index_P logic r; logic [1:0] v; assign v = 2'b10; assign r = v[s.P]; end
  if (1) begin : index_L logic r; logic [1:0] v; assign v = 2'b10; assign r = v[s.L]; end
  if (1) begin : index_N logic r; logic [1:0] v; assign v = 2'b10; assign r = v[s.N]; end
  if (1) begin : concat_E logic r; logic [1:0] t; assign t = {one, s.E}; assign r = t[0]; end
  if (1) begin : concat_K logic r; logic [1:0] t; assign t = {one, s.K}; assign r = t[0]; end
  if (1) begin : concat_P logic r; logic [1:0] t; assign t = {one, s.P}; assign r = t[0]; end
  if (1) begin : concat_L logic r; logic [1:0] t; assign t = {one, s.L}; assign r = t[0]; end
  if (1) begin : concat_N logic r; logic [1:0] t; assign t = {one, s.N}; assign r = t[0]; end
  if (1) begin : port_E logic r; buffer b (.i(s.E), .o(r)); end
  if (1) begin : port_K logic r; buffer b (.i(s.K), .o(r)); end
  if (1) begin : port_P logic r; buffer b (.i(s.P), .o(r)); end
  if (1) begin : port_L logic r; buffer b (.i(s.L), .o(r)); end
  if (1) begin : port_N logic r; buffer b (.i(s.N), .o(r)); end
  if (1) begin : ff_E logic r = 0; always_ff @(posedge k) r <= s.E; end
  if (1) begin : ff_K logic r = 0; always_ff @(posedge k) r <= s.K; end
  if (1) begin : ff_P logic r = 0; always_ff @(posedge k) r <= s.P; end
  if (1) begin : ff_L logic r = 0; always_ff @(posedge k) r <= s.L; end
  if (1) begin : ff_N logic r = 0; always_ff @(posedge k) r <= s.N; end
  if (1) begin : ffif_E logic r = 0; always_ff @(posedge k) if (s.E) r <= 1; else r <= 0; end
  if (1) begin : ffif_K logic r = 0; always_ff @(posedge k) if (s.K) r <= 1; else r <= 0; end
  if (1) begin : ffif_P logic r = 0; always_ff @(posedge k) if (s.P) r <= 1; else r <= 0; end
  if (1) begin : ffif_L logic r = 0; always_ff @(posedge k) if (s.L) r <= 1; else r <= 0; end
  if (1) begin : ffif_N logic r = 0; always_ff @(posedge k) if (s.N) r <= 1; else r <= 0; end
  if (1) begin : func_E logic r; assign r = id(s.E); end
  if (1) begin : func_K logic r; assign r = id(s.K); end
  if (1) begin : func_P logic r; assign r = id(s.P); end
  if (1) begin : func_L logic r; assign r = id(s.L); end
  if (1) begin : func_N logic r; assign r = id(s.N); end
  if (1) begin : nested_E logic r; assign r = n.in.E; end
  if (1) begin : nested_K logic r; assign r = n.in.K; end
  if (1) begin : nested_P logic r; assign r = n.in.P; end
  if (1) begin : nested_L logic r; assign r = n.in.L; end
  if (1) begin : nested_N logic r; assign r = n.in.N; end
  if (1) begin : array_E logic r; assign r = a[1].E; end
  if (1) begin : array_K logic r; assign r = a[1].K; end
  if (1) begin : array_P logic r; assign r = a[1].P; end
  if (1) begin : array_L logic r; assign r = a[1].L; end
  if (1) begin : array_N logic r; assign r = a[1].N; end
  if (1) begin : unpacked_E logic r; assign r = u.E; end
  if (1) begin : unpacked_K logic r; assign r = u.K; end
  if (1) begin : unpacked_P logic r; assign r = u.P; end
  if (1) begin : unpacked_L logic r; assign r = u.L; end
  if (1) begin : unpacked_N logic r; assign r = u.N; end
  task show(input logic want);
    if ({assign_E.r, assign_K.r, assign_P.r, assign_L.r, assign_N.r} !== {5{want}}) $display("T value %b, assign: E %b K %b P %b L %b N %b", want, assign_E.r, assign_K.r, assign_P.r, assign_L.r, assign_N.r);
    if ({comb_E.r, comb_K.r, comb_P.r, comb_L.r, comb_N.r} !== {5{want}}) $display("T value %b, comb: E %b K %b P %b L %b N %b", want, comb_E.r, comb_K.r, comb_P.r, comb_L.r, comb_N.r);
    if ({if_E.r, if_K.r, if_P.r, if_L.r, if_N.r} !== {5{want}}) $display("T value %b, if: E %b K %b P %b L %b N %b", want, if_E.r, if_K.r, if_P.r, if_L.r, if_N.r);
    if ({and_E.r, and_K.r, and_P.r, and_L.r, and_N.r} !== {5{want}}) $display("T value %b, and: E %b K %b P %b L %b N %b", want, and_E.r, and_K.r, and_P.r, and_L.r, and_N.r);
    if ({bitand_E.r, bitand_K.r, bitand_P.r, bitand_L.r, bitand_N.r} !== {5{want}}) $display("T value %b, bitand: E %b K %b P %b L %b N %b", want, bitand_E.r, bitand_K.r, bitand_P.r, bitand_L.r, bitand_N.r);
    if ({eq_E.r, eq_K.r, eq_P.r, eq_L.r, eq_N.r} !== {5{want}}) $display("T value %b, eq: E %b K %b P %b L %b N %b", want, eq_E.r, eq_K.r, eq_P.r, eq_L.r, eq_N.r);
    if ({cond_E.r, cond_K.r, cond_P.r, cond_L.r, cond_N.r} !== {5{want}}) $display("T value %b, cond: E %b K %b P %b L %b N %b", want, cond_E.r, cond_K.r, cond_P.r, cond_L.r, cond_N.r);
    if ({case_E.r, case_K.r, case_P.r, case_L.r, case_N.r} !== {5{want}}) $display("T value %b, case: E %b K %b P %b L %b N %b", want, case_E.r, case_K.r, case_P.r, case_L.r, case_N.r);
    if ({item_E.r, item_K.r, item_P.r, item_L.r, item_N.r} !== {5{want}}) $display("T value %b, item: E %b K %b P %b L %b N %b", want, item_E.r, item_K.r, item_P.r, item_L.r, item_N.r);
    if ({index_E.r, index_K.r, index_P.r, index_L.r, index_N.r} !== {5{want}}) $display("T value %b, index: E %b K %b P %b L %b N %b", want, index_E.r, index_K.r, index_P.r, index_L.r, index_N.r);
    if ({concat_E.r, concat_K.r, concat_P.r, concat_L.r, concat_N.r} !== {5{want}}) $display("T value %b, concat: E %b K %b P %b L %b N %b", want, concat_E.r, concat_K.r, concat_P.r, concat_L.r, concat_N.r);
    if ({port_E.r, port_K.r, port_P.r, port_L.r, port_N.r} !== {5{want}}) $display("T value %b, port: E %b K %b P %b L %b N %b", want, port_E.r, port_K.r, port_P.r, port_L.r, port_N.r);
    if ({ff_E.r, ff_K.r, ff_P.r, ff_L.r, ff_N.r} !== {5{want}}) $display("T value %b, ff: E %b K %b P %b L %b N %b", want, ff_E.r, ff_K.r, ff_P.r, ff_L.r, ff_N.r);
    if ({ffif_E.r, ffif_K.r, ffif_P.r, ffif_L.r, ffif_N.r} !== {5{want}}) $display("T value %b, ffif: E %b K %b P %b L %b N %b", want, ffif_E.r, ffif_K.r, ffif_P.r, ffif_L.r, ffif_N.r);
    if ({func_E.r, func_K.r, func_P.r, func_L.r, func_N.r} !== {5{want}}) $display("T value %b, func: E %b K %b P %b L %b N %b", want, func_E.r, func_K.r, func_P.r, func_L.r, func_N.r);
    if ({nested_E.r, nested_K.r, nested_P.r, nested_L.r, nested_N.r} !== {5{want}}) $display("T value %b, nested: E %b K %b P %b L %b N %b", want, nested_E.r, nested_K.r, nested_P.r, nested_L.r, nested_N.r);
    if ({array_E.r, array_K.r, array_P.r, array_L.r, array_N.r} !== {5{want}}) $display("T value %b, array: E %b K %b P %b L %b N %b", want, array_E.r, array_K.r, array_P.r, array_L.r, array_N.r);
    if ({unpacked_E.r, unpacked_K.r, unpacked_P.r, unpacked_L.r, unpacked_N.r} !== {5{want}}) $display("T value %b, unpacked: E %b K %b P %b L %b N %b", want, unpacked_E.r, unpacked_K.r, unpacked_P.r, unpacked_L.r, unpacked_N.r);
  endtask
endmodule
module top;
  logic k = 0, one = 0, val = 0;
  dut i (.*); other o ();
  initial begin
    #1 one = 1; val = 1; #1 k = 1; #1 k = 0; #10 i.show(1);
    val = 0; #1 k = 1; #1 k = 0; #1 i.show(0);
    $display("T done"); $finish;
  end
endmodule
