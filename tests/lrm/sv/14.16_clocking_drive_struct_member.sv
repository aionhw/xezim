// IEEE 1800-2023 14.16, 7.2: a synchronous drive may write a member of a
// packed-struct clockvar (`cb.s.v <= 1`). The clockvar followed by member
// names is no clocking path of its own, so the drive was dropped and the
// output kept its old value. Covered: module scope, a virtual interface in a
// module and in a class task, a renamed clockvar (`output r = r_int`), a
// nested member, a bit-select of a member and a member drive with `##1`.
`timescale 1ns/1ns
typedef struct packed { logic [3:0] hi; logic [3:0] lo; } nib_t;
typedef struct packed { logic v; logic [7:0] d; nib_t n; } s_t;
interface c1416m_if(input logic clk);
  s_t a, b, r_int, c;
  clocking cb @(posedge clk);
    output a, b;
    output r = r_int;
    output c;
  endclocking
endinterface
class c1416m_drv;
  virtual c1416m_if vif;
  task run();
    @(vif.cb);
    vif.cb.b.v <= 1'b1;
    vif.cb.b.d <= 8'h5a;
    vif.cb.r.n.hi <= 4'h9;
    vif.cb.r.d[7] <= 1'b1;
  endtask
endclass
module c1416m;
  logic clk = 0;
  always #5 clk = ~clk;
  c1416m_if bi(clk);
  virtual c1416m_if vif;
  c1416m_drv dr;
  initial begin
    vif = bi;
    dr = new;
    dr.vif = bi;
    bi.a = '0; bi.b = '0; bi.r_int = '0; bi.c = '0;
    @(bi.cb);
    bi.cb.a.v <= 1'b1;
    vif.cb.a.n.lo <= 4'h3;
    vif.cb.r.v <= 1'b1;
    bi.cb.c.d <= ##1 8'hc3;
    #1 $display("T|14.16|t=%0t a=%h r=%h c=%h", $time, bi.a, bi.r_int, bi.c);
    @(bi.cb);
    #1 $display("T|14.16|t=%0t c=%h", $time, bi.c);
    dr.run();
    @(bi.cb);
    #1 $display("T|14.16|t=%0t b=%h r=%h c=%h", $time, bi.b, bi.r_int, bi.c);
    $finish;
  end
endmodule
