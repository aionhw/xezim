// IEEE 1800-2023 14.13, 7.2: a member of a packed-struct clocking input
// (`cb.s.v`) reads that member of the clockvar's sample. The clockvar
// followed by member names is no clocking path of its own, so the read gave
// x (or a 32-bit 0 in a module task) while the whole clockvar read right.
// Covered: module scope, a module task, a virtual interface in a module and
// in a class task, a renamed clockvar (`input r = r_int`), an interface port,
// a nested member, a signed member, a bit-select of a member, the #1step sample (the class
// task reads the member as sampled at t=15, after the t=5 increment) and x
// before the first clocking event.
`timescale 1ns/1ns
typedef struct packed { logic [3:0] hi; logic [3:0] lo; } nib_t;
typedef struct packed { logic v; logic [7:0] d; nib_t n; logic signed [3:0] k; } s_t;
interface c1413m_if(input logic clk, inout wire s_t w);
  s_t s, r_int;
  clocking cb @(posedge clk);
    input s;
    input r = r_int;
    input w;
  endclocking
endinterface
class c1413m_mon;
  virtual c1413m_if vif;
  task run();
    @(vif.cb);
    $display("T|14.13|class v=%b d=%h hi=%h d7=%b r.v=%b r.lo=%h w.d=%h",
             vif.cb.s.v, vif.cb.s.d, vif.cb.s.n.hi, vif.cb.s.d[7],
             vif.cb.r.v, vif.cb.r.n.lo, vif.cb.w.d);
  endtask
endclass
module c1413m;
  logic clk = 0;
  always #5 clk = ~clk;
  wire s_t w;
  s_t w_drv = '{v:1'b1, d:8'h3c, n:'{hi:4'h1, lo:4'h2}, k:4'sd0};
  assign w = w_drv;
  c1413m_if bi(.clk, .w);
  virtual c1413m_if vif;
  c1413m_mon m;
  task automatic show();
    $display("T|14.13|task v=%b d=%h hi=%h k=%0d", bi.cb.s.v, bi.cb.s.d, bi.cb.s.n.hi, bi.cb.s.k);
  endtask
  always @(posedge clk) bi.s.d <= bi.s.d + 8'h01;
  initial begin
    vif = bi;
    m = new;
    m.vif = bi;
    bi.s = '{v:1'b1, d:8'ha0, n:'{hi:4'h9, lo:4'h6}, k:-4'sd3};
    bi.r_int = '{v:1'b1, d:8'h00, n:'{hi:4'h0, lo:4'h7}, k:4'sd0};
    $display("T|14.13|before v=%b d=%h", bi.cb.s.v, vif.cb.s.d);
    @(bi.cb);
    $display("T|14.13|module v=%b d=%h hi=%h d7=%b r.lo=%h w.v=%b",
             bi.cb.s.v, vif.cb.s.d, bi.cb.s.n.hi, bi.cb.s.d[7], bi.cb.r.n.lo,
             vif.cb.w.v);
    show();
    m.run();
    $finish;
  end
endmodule
