// Sampled-value functions (§16.9.3) of every kind the compiler takes and of
// each kind it leaves to the interpreter, in assertions whose actions count
// passes and failures, in a procedure and in an action block. clk and ck3
// rise together at 5, 15, ..., 195; ck2 rises at 7, 21, ....
`timescale 1ps/1ps
package pk;
  logic [3:0] pw = 4'h2;
endpackage

class box;
  logic [3:0] f = 0;
endclass

// The same names in two instances, each watching its own cells.
module smp_sub(input logic clk, input logic [7:0] i);
  logic [3:0] w = 4'h1;
  int sp = 0, sf = 0;
  always @(posedge clk) w <= w + i[1:0];
  a_sub: assert property (@(posedge clk) $past(w) != i[3:0] || $stable(w)) sp++; else sf++;
endmodule

// A checker bound into the top: its names are its ports.
module smp_chk(input logic clk, input logic [3:0] w, input logic a);
  int cp = 0, cf = 0;
  a_chk: assert property (@(posedge clk) $changed(w) |-> !$fell(a)) cp++; else cf++;
  initial #192 $display("T chk pass %0d fail %0d", cp, cf);
endmodule

module top;
  logic clk = 0, ck2 = 0, ck3 = 0;
  initial forever #5 clk = ~clk;
  initial forever #5 ck3 = ~ck3;
  initial forever #7 ck2 = ~ck2;
  int pc [14], fc [14];
  logic [7:0] v = 8'h3c, xv = 8'bx;
  logic a = 0, b = 0, en = 1, xa = 1'bz;
  logic [3:0] w = 4'h9;
  logic signed [2:0] sa = -3'sd2;
  logic [3:0] u = 4'h1;
  logic [3:0] mem [0:3];
  int j = 0, rc = 0, ac = 0, k = 0;
  int np [3], nf [3];
  int dq [$];
  real r = 1.5;
  string s = "ab";
  box bx = new;

  function automatic logic [3:0] bump();
    k++;
    return k[3:0];
  endfunction

  smp_sub u1 (.clk(clk), .i(v));
  smp_sub u2 (.clk(ck2), .i(xv));
  bind top smp_chk c1 (.clk(clk), .w(w), .a(a));

  // The same text in two generate scopes and at the top.
  for (genvar g = 0; g < 2; g++) begin : gb
    logic [3:0] w = 4'(g);
    always @(posedge clk) w <= w + 4'(g) + 1;
    a_g: assert property (@(posedge clk) $past(w, 2) != top.w) pc[12+g]++; else fc[12+g]++;
  end

  // $past with a number of ticks, a gate and its own clock; the first ticks
  // read the operand's default value (its initializer).
  a0: assert property (@(posedge clk) $past(w, 2, en, @(posedge ck2)) != 4'h9 || a) pc[0]++; else fc[0]++;
  // x and z bits; $rose and $fell look at the least significant bit.
  a1: assert property (@(posedge clk) $rose(xv) || $fell(v) || ($past(xv) === 8'bx)) pc[1]++; else fc[1]++;
  // A signed operand next to a wider unsigned one keeps its own width and
  // sign through $past (§11.8.1).
  a2: assert property (@(posedge clk) ($past(sa) < -3'sd1) == ($past(sa + u) > 4'd2)) pc[2]++; else fc[2]++;
  // A member of the package and an element behind a variable select.
  a3: assert property (@(posedge clk) $stable(pk::pw) && $past(mem[j]) != 4'hf) pc[3]++; else fc[3]++;
  // Two clocks in the same time slot, and disable iff with a sampled-value
  // function (§16.12).
  a4: assert property (@(posedge ck3) disable iff ($past(b)) $changed(v) |-> ##1 $past(v) != v) pc[4]++; else fc[4]++;
  // The operand written in the clock's time slot: the Preponed sample counts.
  a5: assert property (@(posedge clk) $past(u) + 4'd1 != u || $rose(a)) pc[5]++; else fc[5]++;
  // Left to the interpreter: a call with a side effect, a class member, a
  // queue, a real and a string.
  a6: assert property (@(posedge clk) $past(bump()) != 4'hf) pc[6]++; else fc[6]++;
  a7: assert property (@(posedge clk) $stable(bx.f) || a) pc[7]++; else fc[7]++;
  a8: assert property (@(posedge clk) $past(dq.size()) < 9) pc[8]++; else fc[8]++;
  a9: assert property (@(posedge clk) $past(r) < 9.0) pc[9]++; else fc[9]++;
  a10: assert property (@(posedge clk) $past(s) != "zz") pc[10]++; else fc[10]++;
  // Sampled-value functions of sampled-value functions: the outer operand
  // reads the inner function's history, from the first ticks on.
  a12: assert property (@(posedge clk) $stable($past(v)) || $rose(a)) np[0]++; else nf[0]++;
  a13: assert property (@(posedge clk) $past($past(w, 2), 3) != 4'h9 || a) np[1]++; else nf[1]++;
  a14: assert property (@(posedge clk) $changed($past(u, 1, en)) || b) np[2]++; else nf[2]++;
  // In an action block.
  a11: assert property (@(posedge clk) a || b) pc[11]++; else if ($rose(b) || $past(w) == 4'h9) ac++;

  // Outside an assertion.
  always @(posedge clk) if ($rose(a) || $past(v, 1) == 8'h3c) rc++;

  always @(posedge clk) u <= u + 4'd3;

  initial begin
    foreach (mem[i]) mem[i] = 4'(i);
    #5 a = 1; w = 4'h4;
    #7 v = 8'h5a; sa = 3'sd3; xv = 8'b1x0z_01xz;
    #10 xa = 1'b1; b = 1; dq.push_back(1); bx.f = 4'h3;
    #3 a = 0; v = 8'h3d; w = 4'h9;
    #10 j = 1; mem[1] = 4'h0; en = 0; r = 2.5; s = "cd";
    #10 a = 1; v = 8'h11; sa = -3'sd4; xv = 8'h01; b = 0;
    #10 b = 1; v = 8'h03; en = 1;
    #10 b = 0; a = 0; xa = 1'bx; v = 8'h00; xv = 8'h00;
    #10 xv = 8'bz; w = 4'hx; sa = 3'sbx1z;
    #10 a = 1; v = 8'h04; mem[j] = 4'hf; dq.push_back(2);
    #10 xv = 8'h04; w = 4'h2; bx.f = 4'h7; sa = 3'sd1;
    #10 a = 0; b = 1; v = 8'h05; j = 3;
    #10 b = 0; xv = 8'bx; w = 4'h9;
    #10 a = 1; v = 8'h81; mem[3] = 4'h1;
    #10 a = 0; xv = 8'h80; en = 0; b = 1;
    #10 b = 0; v = 8'h00;
    #48 foreach (pc[i]) $display("T %0d pass %0d fail %0d", i, pc[i], fc[i]);
    $display("T sub pass %0d %0d fail %0d %0d", u1.sp, u2.sp, u1.sf, u2.sf);
    $display("T proc %0d action %0d calls %0d", rc, ac, k);
    foreach (np[i]) $display("T nest %0d pass %0d fail %0d", i, np[i], nf[i]);
    $finish;
  end
endmodule
