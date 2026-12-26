// c1_module_helper: an event-driven testbench that crosses into a model
// through module-scope helper functions, the shape of a bridge between a
// testbench and a behavioural model. On every sample edge the testbench
// calls three helpers of its own instance; each calls a helper of a child
// instance hierarchically, and that helper records the crossing in its own
// instance's ring buffer, counters and flags. 200000 edges, 600000
// crossings. Prints one result line.
`timescale 1ps/1ps
module model;
  int    lo_a, lo_b;
  int    node_v;
  int    x_kind, x_v, x_seq;
  localparam int QDEPTH = 1024;
  int    q_kind [QDEPTH];
  int    q_v    [QDEPTH];
  int    q_wr, q_rd, q_dropped;

  function automatic void note(input int kind, input int v);
    x_kind = kind;
    x_v    = v;
    if ((q_wr - q_rd) >= QDEPTH) begin
      q_dropped++;
    end else begin
      q_kind[q_wr % QDEPTH] = kind;
      q_v   [q_wr % QDEPTH] = v;
      q_wr++;
    end
    if (q_wr - q_rd > 8) q_rd = q_wr - 8;
    x_seq++;
  endfunction

  function automatic int apply(input int node, input int v);
    case (node)
      0: lo_a = (v > 16);
      1: lo_b = (v > 16);
      default: q_dropped++;
    endcase
    note(1, v);
    return 0;
  endfunction

  function automatic int read(input int node);
    int v;
    v = (node == 0) ? node_v : -node_v;
    note(2, v);
    return v;
  endfunction

  always @(lo_a) node_v = node_v + (lo_a ? 2 : -1);
endmodule

module bench;
  int log_n, acc;
  model core ();
  function automatic int set(input int node, input int v);
    log_n = log_n + 1;
    acc = acc + v;
    return core.apply(node, v);
  endfunction
  function automatic int get(input int node);
    log_n = log_n + 1;
    return core.read(node);
  endfunction

  logic samp = 1'b0;
  int ticks, rc, va;
  always #50 samp = ~samp;
  always @(posedge samp) begin
    va = get(0);
    ticks++;
    rc = set(0, (ticks % 3 == 0) ? 33 : 0);
    rc = set(1, (ticks % 5 == 0) ? 33 : 0);
    if (ticks == 200000) begin
      $display("ticks=%0d log_n=%0d acc=%0d seq=%0d wr=%0d rd=%0d drop=%0d kind=%0d v=%0d node=%0d",
               ticks, log_n, acc, core.x_seq, core.q_wr, core.q_rd, core.q_dropped,
               core.x_kind, core.x_v, va);
      $finish;
    end
  end
endmodule

module top;
  bench b ();
endmodule
