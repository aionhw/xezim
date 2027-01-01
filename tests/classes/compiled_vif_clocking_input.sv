interface ifc (input logic clk);
  logic [3:0] a = 4'd5;
  clocking cb @(posedge clk);
    input a;
  endclocking
endinterface

class cfg;
  virtual ifc vif;
  bit on = 1;
endclass

class monitor;
  cfg m_cfg;
  logic [3:0] x;

  function void run(int mode);
    repeat (1500) begin
      case (mode)
        0: x = m_cfg.vif.a;
        1: x = m_cfg.vif.cb.a;
        2: x = m_cfg.on ? m_cfg.vif.a : 4'd0;
        3: x = m_cfg.on ? m_cfg.vif.cb.a : 4'd0;
      endcase
    end
  endfunction
endclass

module top;
  logic clk = 0;
  ifc bus(clk);
  cfg c = new;
  monitor m = new;
  int fail = 0;

  task automatic check_modes(
      input string tag,
      input logic [3:0] exp_live,
      input logic [3:0] exp_cb
  );
    m.run(0);
    if (m.x !== exp_live) begin
      $display("TAG_FAIL %s mode=0 got=%b exp=%b", tag, m.x, exp_live);
      fail++;
    end
    m.run(1);
    if (m.x !== exp_cb) begin
      $display("TAG_FAIL %s mode=1 got=%b exp=%b", tag, m.x, exp_cb);
      fail++;
    end
    m.run(2);
    if (m.x !== exp_live) begin
      $display("TAG_FAIL %s mode=2 got=%b exp=%b", tag, m.x, exp_live);
      fail++;
    end
    m.run(3);
    if (m.x !== exp_cb) begin
      $display("TAG_FAIL %s mode=3 got=%b exp=%b", tag, m.x, exp_cb);
      fail++;
    end
  endtask

  initial begin
    c.vif = bus;
    m.m_cfg = c;

    // Before first posedge clk: live a is 5, cb.a has not sampled yet (4'bxxxx).
    check_modes("t0", 4'd5, 4'bxxxx);

    // First posedge clk at t=5 samples a=5; then live a changes to 11 without a clock edge.
    #5 clk = 1;
    #1 bus.a = 4'd11;
    #1 check_modes("after_posedge1", 4'd11, 4'd5);

    // Negedge clk must not resample cb.a.
    #3 clk = 0;
    #1 check_modes("after_negedge", 4'd11, 4'd5);

    // Second posedge clk samples a=13; then live a changes to 2.
    #1 bus.a = 4'd13;
    #3 clk = 1;
    #1 bus.a = 4'd2;
    #1 check_modes("after_posedge2", 4'd2, 4'd13);

    // Also exercise false arm of ternary in modes 2 and 3.
    c.on = 0;
    m.run(2);
    if (m.x !== 4'd0) begin
      $display("TAG_FAIL off mode=2 got=%b exp=0000", m.x);
      fail++;
    end
    m.run(3);
    if (m.x !== 4'd0) begin
      $display("TAG_FAIL off mode=3 got=%b exp=0000", m.x);
      fail++;
    end

    if (fail == 0)
      $display("TAG_PASS");
    $finish;
  end
endmodule
