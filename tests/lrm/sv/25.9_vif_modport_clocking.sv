// IEEE 1800-2023 25.5, 25.9, 14.13: a clocking block reached through a
// modport of a virtual interface (`@(vif.mp.cb)`) is the bound instance's
// block. The rebased chain kept the modport (`u.mp.cb`), named no clocking
// block, and the wait returned at once: a `forever` around it spun at time 0.
// Covered: `@(vif.mp.cb)` in a class task, through a class handle
// (`cfg.vif.mp.cb`) with `iff` on a clockvar, a clockvar event
// `@(vif.mp.cb.d)`, a module-scope virtual interface (`mv.mp.cb`), a clockvar
// read and a clocking drive through the modport.
`timescale 1ns/1ns
interface c259m_if(input bit clk);
  logic d;
  logic o;
  clocking cb @(negedge clk);
    input d;
    output o;
  endclocking
  modport mp(clocking cb);
endinterface
class c259m_cfg;
  virtual c259m_if vif;
endclass
class c259m_mon;
  virtual c259m_if vif;
  c259m_cfg cfg;
  int n_cb, n_cfg_iff, n_d;
  task run();
    fork
      forever begin @(vif.mp.cb); n_cb++; if (n_cb > 50) break; end
      forever begin @(cfg.vif.mp.cb iff cfg.vif.mp.cb.d); n_cfg_iff++; if (n_cfg_iff > 50) break; end
      forever begin @(vif.mp.cb.d); n_d++; if (n_d > 50) break; end
    join_none
  endtask
  task rd();
    @(vif.mp.cb);
    $display("T|25.9|t=%0t vif.mp.cb.d=%b", $time, vif.mp.cb.d);
  endtask
endclass
module c259m;
  bit clk;
  always #5 clk = ~clk;
  c259m_if u(clk);
  virtual c259m_if mv;
  c259m_mon m;
  int k;
  initial begin
    u.d = 0;
    mv = u;
    m = new;
    m.vif = u;
    m.cfg = new;
    m.cfg.vif = u;
    m.run();
    fork forever begin @(mv.mp.cb); k++; if (k > 50) break; end join_none
    #22 u.d = 1;
    #10 m.rd();
    #10 u.d = 0;
    #3 mv.mp.cb.o <= 1;
    #20 $display("T|25.9|t=%0t vif.mp.cb=%0d cfg.vif.mp.cb iff d=%0d vif.mp.cb.d=%0d mv.mp.cb=%0d o=%b",
                 $time, m.n_cb, m.n_cfg_iff, m.n_d, k, u.o);
    $finish;
  end
endmodule
