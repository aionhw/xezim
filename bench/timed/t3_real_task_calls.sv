// An event-driven block that does its real arithmetic in subroutines, the
// way a generated behavioural model is often written: on every wake it calls
// a real function (`phi1`, `$exp`), a task with real inputs, real outputs
// and a local real matrix (`advance`), and a function with an inout real
// formal (`publish`), then re-arms itself with `wake <= #(h) gen`.
// About 200000 wakes; one result line.
`timescale 1fs/1fs
module top;
  localparam int N = 3;
  real u = 0.0;
  real s [0:N-1];
  real lam [0:N-1];
  real b [0:N-1];
  real c [0:N-1];
  real t_last = 0.0, v = 0.0, held = 0.0, acc = 0.0;
  int  wake = 0, gen = 0, n_wake = 0, n_pub = 0;

  function automatic real phi1(input real z);
    if (z > -1.0e-5 && z < 1.0e-5)
      return 1.0 + z * (0.5 + z * (1.0 / 6.0 + z / 24.0));
    return ($exp(z) - 1.0) / z;
  endfunction

  // Advance every mode over h seconds; report the output and its slope.
  task automatic advance(input real h, input real uin, output real y, output real dy);
    int i, k;
    real e, p;
    real m [0:N-1][0:1];
    for (i = 0; i < N; i = i + 1) begin
      e = $exp(lam[i] * h);
      p = phi1(lam[i] * h);
      m[i][0] = e;
      m[i][1] = h * p;
    end
    y = 0.0;
    dy = 0.0;
    for (k = 0; k < N; k = k + 1) begin
      s[k] = m[k][0] * s[k] + m[k][1] * b[k] * uin;
      y = y + c[k] * s[k];
      dy = dy + c[k] * (lam[k] * s[k] + b[k] * uin);
    end
  endtask

  // Publish `y` when it moved by more than a relative tolerance; `last`
  // holds the published value between calls.
  function automatic int publish(input real y, inout real last);
    real d;
    d = y - last;
    if (d < 0.0) d = -d;
    if (d > 1.0e-6 * ((y < 0.0 ? -y : y) + 1.0e-9)) begin
      last = y;
      return 1;
    end
    return 0;
  endfunction

  real h, y, dy, h_next;
  always @(u or wake) begin : step
    n_wake = n_wake + 1;
    h = ($realtime - t_last) * 1.0e-15;
    if (h > 0.0) advance(h, u, y, dy);
    else advance(0.0, u, y, dy);
    t_last = $realtime;
    v = y;
    n_pub = n_pub + publish(y, held);
    acc = acc + phi1(-1.0e-3 * n_wake) * y;
    h_next = (dy < 0.0 ? -dy : dy) > 0.0 ? 1.0e-4 / (dy < 0.0 ? -dy : dy) : 1.0e-9;
    if (h_next > 1.0e-9) h_next = 1.0e-9;
    if (h_next < 1.0e-12) h_next = 1.0e-12;
    gen = gen + 1;
    wake <= #(h_next * 1.0e15) gen;
  end

  initial begin
    lam[0] = -2.0e5; lam[1] = -1.1e6; lam[2] = -4.3e7;
    b[0] = 3.0e3; b[1] = -1.2e3; b[2] = 4.0e2;
    c[0] = 0.6; c[1] = 0.3; c[2] = 0.1;
    for (int i = 0; i < N; i++) s[i] = 0.0;
    repeat (40) begin
      u = 1.0 - u;
      #(5.0e9);                 // 5 us per input level
    end
    $display("wakes=%0d pubs=%0d v=%0.12g held=%0.12g acc=%0.12g", n_wake, n_pub, v, held, acc);
    $finish;
  end
endmodule
