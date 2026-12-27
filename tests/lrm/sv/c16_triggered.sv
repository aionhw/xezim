// §16.9.11, §16.10, §16.13.5, §16.13.6: sequence methods
// `triggered` / `matched` on plain, argument, formal-argument and
// procedural readings, with local variables flowing out.
module c16_triggered;
  logic clk = 0, clk2 = 0;
  always #5 clk = !clk;
  always #7 clk2 = !clk2;
  default clocking cb @(posedge clk); endclocking

  logic a = 1, b = 1, z = 1;
  int pc = 0, fc = 0;

  // Plain unclocked sequence: the clock is inferred from the context.
  sequence s_plain; a ##1 b; endsequence
  a_plain: assert property (@(posedge clk) s_plain.triggered |-> 1'b1)
    pc++; else fc++;

  // With arguments.
  sequence s_args(x, y); x ##1 y; endsequence
  a_args: assert property (@(posedge clk) s_args(a, b).triggered |-> 1'b1)
    pc++; else fc++;

  // Formal arguments of type sequence and untyped.
  sequence e_seq(sequence s, untyped u); s.triggered ##1 u; endsequence
  int cov_seqformal = 0, cov_untyped = 0;
  c_seqformal: cover property (@(posedge clk) e_seq(s_plain, z)) cov_seqformal++;
  sequence e_untyped(u); u.triggered; endsequence
  c_untyped: cover property (@(posedge clk) e_untyped(s_plain)) cov_untyped++;

  // Local variable flows out of `triggered` (§16.10).
  sequence s_lv(local output int lv); (a, lv = 5); endsequence
  sequence s_flow; int v1; s_lv(v1).triggered ##1 (b && (v1 == 5)); endsequence
  a_flow: assert property (@(posedge clk) s_flow) pc++; else fc++;

  // Two matches ending together fork the thread over both valuations.
  sequence s_or(local output int lv);
    ((a, lv = 1)) or ((b, lv = 2));
  endsequence
  // Only the second valuation satisfies this: the thread must fork.
  sequence s_fork; int v1; s_or(v1).triggered ##1 (v1 == 2); endsequence
  a_fork: assert property (@(posedge clk) s_fork) pc++; else fc++;

  // `matched` across clocks, and with a local flowing out.
  sequence s_mc; @(posedge clk) a ##1 b; endsequence
  a_matched: assert property (@(posedge clk2) s_mc.matched |-> 1'b1)
    pc++; else fc++;
  sequence s_mlv(x, y, lv); (x, lv = 5) ##1 y; endsequence
  sequence s_mflow; int lv; s_mlv(a, b, lv).matched ##1 (lv == 5); endsequence
  int cov_mflow = 0;
  c_mflow: cover property (@(posedge clk) s_mflow) cov_mflow++;

  // $past / $rose of `triggered` (§16.9.3, §16.13.6).
  logic b1 = 1;
  sequence s_one; @(posedge clk) b1; endsequence
  int cov_past = 0, cov_rose = 0;
  c_past: cover property (@(posedge clk) $past(s_one.triggered)) cov_past++;
  c_rose: cover property (@(posedge clk) $rose(s_one.triggered)) cov_rose++;

  // An empty match does not activate `triggered` (§16.9.11).
  logic req = 0;
  sequence s_empty; (req == 1'b1)[*0:1]; endsequence
  int cov_empty = 0;
  c_empty: cover property (@(posedge clk) s_empty.triggered) cov_empty++;

  // $inferred_clock binds to the context clock (§16.13.6).
  sequence s_inf(event e = $inferred_clock); @(e) a; endsequence
  a_inf: assert property (@(posedge clk) s_inf.triggered) pc++; else fc++;

  // Procedural readings: wait on a clocked and on an unclocked
  // (default-clocking) sequence.
  int waited = 0;
  initial begin
    wait (s_mc.triggered);
    waited++;
    if (s_mc.triggered) waited++;
  end
  initial begin
    wait (s_plain.triggered);
    waited += 10;
  end

  initial begin
    #6 b1 = 0;
    repeat (6) @(posedge clk);
    #1;
    $display("T|trig|pc=%0d fc=%0d seqformal=%0d untyped=%0d mflow=%0d past=%0d rose=%0d empty=%0d waited=%0d",
             pc, fc, cov_seqformal, cov_untyped, cov_mflow, cov_past, cov_rose,
             cov_empty, waited);
    $finish;
  end
endmodule
