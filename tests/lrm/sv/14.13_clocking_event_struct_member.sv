// IEEE 1800-2023 14.13, 7.2, 9.4.2: an event control on a member of a
// packed-struct clocking input (`@(cb.s.a)`) waits for that member's sampled
// value to change, at a clocking event. The clockvar followed by member names
// is no `<block>.<clockvar>` path, so the wait armed on a signal that does not
// exist and returned at once: a `forever` around it spun at time 0.
// Covered: module scope (a process and an always block), a virtual interface
// in a class task, posedge and negedge, a nested member, a bit-select of a
// member, `iff`, no wake on another member's change or on a glitch between
// clocking events, and `always_comb` / `assign` reading a member.
`timescale 1ns/1ns
typedef struct packed { logic [3:0] d; struct packed { logic hi; logic lo; } n; logic a; logic b; } c1413e_s;
interface c1413e_if(input logic clk);
  c1413e_s s;
  clocking cb @(posedge clk);
    input s;
  endclocking
endinterface
class c1413e_mon;
  virtual c1413e_if vif;
  int na, nb, nhi, nd0, niff;
  task run();
    fork
      forever begin @(vif.cb.s.a); na++; if (na > 20) break; end
      forever begin @(posedge vif.cb.s.b); nb++; if (nb > 20) break; end
      forever begin @(vif.cb.s.n.hi); nhi++; if (nhi > 20) break; end
      forever begin @(vif.cb.s.d[0]); nd0++; if (nd0 > 20) break; end
      forever begin @(vif.cb.s.a iff vif.cb.s.b); niff++; if (niff > 20) break; end
    join_none
  endtask
endclass
module c1413e;
  logic clk = 0;
  always #5 clk = ~clk;
  c1413e_if u(clk);
  c1413e_mon m;
  int ma, mpb, mnb, md;
  logic y, z;
  logic [3:0] dd;
  always @(u.cb.s.a) ma++;
  always @(u.cb.s.a) z = u.cb.s.a;
  always_comb y = u.cb.s.a;
  assign dd = u.cb.s.d;
  initial forever begin @(posedge u.cb.s.b); mpb++; if (mpb > 20) break; end
  initial forever begin @(negedge u.cb.s.b); mnb++; if (mnb > 20) break; end
  initial forever begin @(u.cb.s.d[1:0]); md++; if (md > 20) break; end
  initial begin
    u.s = '0;
    m = new;
    m.vif = u;
    m.run();
    #12 u.s.a = 1;                          // t=12, sampled at 15
    #4 $display("T|14.13|t=%0t y=%b z=%b dd=%h", $time, y, z, dd);
    #6 u.s.d = 4'h3;                        // t=22: only d moves, no wake on a
    #11 u.s.b = 1;                          // t=33: posedge b at 35
    #10 begin u.s.n.hi = 1; u.s.a = 0; end  // t=43
    #4 $display("T|14.13|t=%0t y=%b z=%b dd=%h", $time, y, z, dd);
    #9 u.s.b = 0;                           // t=56: negedge b at 65
    #10 begin u.s.a = 1; u.s.b = 1; end     // t=66: a iff b at 75
    #12 u.s.a = 0;                          // t=78
    #1 u.s.a = 1;                           // t=79: glitch, no event at 85
    #20;
    $display("T|14.13|class a=%0d posedge b=%0d n.hi=%0d d[0]=%0d a iff b=%0d",
             m.na, m.nb, m.nhi, m.nd0, m.niff);
    $display("T|14.13|module a=%0d posedge b=%0d negedge b=%0d d[1:0]=%0d",
             ma, mpb, mnb, md);
    $finish;
  end
endmodule
