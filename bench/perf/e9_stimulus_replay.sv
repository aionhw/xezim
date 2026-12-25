// e9_stimulus_replay: a testbench process that replays a recorded real
// stimulus and logs every row, the way an equivalence bench drives a
// real-number model: a module-level array of binary64 bit patterns,
// `repeat (n) begin #d x = $bitstoreal(v[k]); $fwrite(...); k++; end`
// runs of equal delays, then a run whose rows have no delay between them
// (back to back, without yielding) and a run whose delay comes from a
// table (`#(dly)` with a real `dly`). A trivial consumer reacts to every
// input change. One unit is one row. The log (`e9_replay.txt`) is the
// data a verdict would be computed from; it must be byte-identical across
// simulators, and the CHECKSUM line summarizes it.
`timescale 1fs/1fs
module top;
`ifndef N
  `define N 300000
`endif
  localparam int ROWS = 4096;
  reg [63:0] stim [0:ROWS-1];
  reg [63:0] dly_tab [0:3];
  real in_v = 0.0, out_v = 0.0, x = 0.0, dly = 0.0;
  int k = 0, fd = 0, n_out = 0, n_run = 0, i = 0;

  // The consumer: a first-order lag, one update per input change.
  always @(in_v) begin
    out_v = out_v + 0.25 * (in_v - out_v);
    n_out = n_out + 1;
  end

  initial if ($test$plusargs("bench_setup")) $finish;

  initial begin
    // The stimulus: a triangle with a small deterministic ripple.
    for (i = 0; i < ROWS; i++) begin
      x = (i % 256 < 128 ? i % 256 : 256 - i % 256) / 128.0 + 1.0e-3 * ((i * 37) % 11);
      stim[i] = $realtobits(x);
    end
    for (i = 0; i < 4; i++) dly_tab[i] = $realtobits(1000.0 * (i + 1) + 0.5 * i);
    fd = $fopen("e9_replay.txt", "w");
    in_v = $bitstoreal(stim[0]);
    $fwrite(fd, "%.9e %.9g\n", $realtime / 1.0e15, out_v);
    k++;
    // Runs of equal literal delays: most of the rows.
    repeat (`N / 2) begin
      #2450 in_v = $bitstoreal(stim[k % ROWS]);
      $fwrite(fd, "%.9e %.9g\n", $realtime / 1.0e15, out_v);
      k++;
    end
    // Groups of rows that share one wait.
    repeat (`N / 8) begin
      #3000;
      repeat (2) begin
        in_v = $bitstoreal(stim[k % ROWS]);
        $fwrite(fd, "%.9e %.9g\n", $realtime / 1.0e15, out_v);
        k++;
      end
    end
    // Delays read from a table, as a real.
    for (int r = 0; r < `N / 4; r++) begin
      dly = $bitstoreal(dly_tab[r % 4]);
      #(dly);
      in_v = $bitstoreal(stim[k % ROWS]);
      $fwrite(fd, "%.9e %.9g\n", $realtime / 1.0e15, out_v);
      k++;
      n_run++;
    end
    #1;
    $fclose(fd);
    $display("CHECKSUM e9_stimulus_replay events=%0d consumed=%0d table_rows=%0d out=%0.15g bits=%h",
             k, n_out, n_run, out_v, $realtobits(out_v));
    $finish;
  end
endmodule
