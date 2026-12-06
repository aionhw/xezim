// IEEE 1800-2023 §3.12.1, §6.20.2, §7.4.5, §13.4.2, §20.7, §35.5.4:
// lone-top shadowed $unit DPI exports keep 2D/3D/ranged $unit parameters,
// recursive and cross-export dispatch across the compiled tier, and static
// output formal persistence when top shadows a function with a task.
localparam int K = 5;
localparam int A2D[2][3] = '{'{1, 2, 3}, '{4, 5, 6}};
localparam int A3D[2][2][2] = '{'{'{1, 2}, '{3, 4}}, '{'{5, 6}, '{7, 8}}};
localparam int R1D[3:1] = '{10, 20, 30};

function automatic int f_rec(input int n);
  if (n <= 0)
    return A2D[1][2] + A3D[1][1][0] + $left(R1D) * 10 + $right(R1D) + R1D[3];
  return n + f_rec(n - 1);
endfunction
export "DPI-C" dpi_iso_rec_c = function f_rec;

function automatic int f_b(input int x);
  return x + 10;
endfunction
export "DPI-C" dpi_iso_fb_c = function f_b;

function automatic int f_a(input int x);
  return f_b(x) + 4;
endfunction
export "DPI-C" dpi_iso_fa_c = function f_a;

task automatic t_rec(input int n, output int res);
  int sub;
  if (n <= 0) begin
    res = 1;
  end else begin
    t_rec(n - 1, sub);
    res = n + sub;
  end
endtask
export "DPI-C" dpi_iso_trec_c = task t_rec;

function int f_stat_out(input int x, output int o);
  if (x > 0) o = o + x;
  return o;
endfunction
export "DPI-C" dpi_iso_stat_out_c = function f_stat_out;

function automatic int f_blk(input int x);
  int r1, r2;
  begin
    int K = 99;
    r1 = K + x;
  end
  begin : blk_arr
    int A2D[3] = '{7, 8, 9};
    r2 = A2D[0] * 100 + A2D[1] * 10 + A2D[2];
  end
  return r1 * 10000 + r2 * 10 + K + A2D[1][2];
endfunction
export "DPI-C" dpi_iso_blk_c = function f_blk;

task automatic t_susp(input int x, output int res);
  #2;
  res = x + f_b(x);
  #2;
endtask
export "DPI-C" dpi_iso_tsusp_c = task t_susp;

module top;
  import "DPI-C" context function int dpi_iso_call_rec(input int reps, input int n);
  import "DPI-C" context function int dpi_iso_call_fa(input int reps, input int x);
  import "DPI-C" context task dpi_iso_call_trec(input int n, output int r);
  import "DPI-C" context function int dpi_iso_call_stat_out(input int x);
  import "DPI-C" context function int dpi_iso_call_blk(input int x);
  import "DPI-C" context task dpi_iso_call_tsusp(input int x, output int r);

  function automatic int f_rec(input int n);
    return n + 1000;
  endfunction
  function automatic int f_b(input int x);
    return x + 9000;
  endfunction
  function automatic int f_a(input int x);
    return x + 8000;
  endfunction
  function automatic int t_rec(input int n);
    return n + 7000;
  endfunction
  task f_stat_out(input int x, output int o);
    if (x > 0) o = o + x * 100;
  endtask
  function automatic int f_blk(input int x);
    return x + 5000;
  endfunction
  function automatic int t_susp(input int x);
    return x + 6000;
  endfunction

  int top_o1, top_o2, tr, ts_out, mid_fb, mid_ts;
  initial begin
    // A2D[1][2]=6, A3D[1][1][0]=7, $left=3, $right=1, R1D[3]=10 => base=54; +3+2+1=60.
    if (dpi_iso_call_rec(1, 3) != 60 || dpi_iso_call_rec(1050, 3) != 60 || f_rec(3) != 1003)
      $fatal(1, "Shadowed $unit recursive export and 2D/3D/ranged unit params");
    if (dpi_iso_call_fa(1, 3) != 17 || dpi_iso_call_fa(1050, 3) != 17 ||
        f_a(3) != 8003 || f_b(3) != 9003)
      $fatal(1, "Shadowed $unit cross-export call across tier threshold");
    dpi_iso_call_trec(3, tr);
    if (tr != 7 || t_rec(3) != 7003)
      $fatal(1, "Shadowed $unit recursive task vs top function");
    f_stat_out(3, top_o1);
    f_stat_out(0, top_o2);
    if (top_o1 != 300 || top_o2 != 300 ||
        dpi_iso_call_stat_out(4) != 4 || dpi_iso_call_stat_out(0) != 4)
      $fatal(1, "Shadowed $unit static output formal vs top task");
    // r1=100, r2=789, K=5, A2D[1][2]=6 => 1000000 + 7890 + 11 = 1007901.
    if (dpi_iso_call_blk(1) != 1007901 || f_blk(1) != 5001)
      $fatal(1, "Block-local var must hide $unit localparam in shadowed export");
    fork
      dpi_iso_call_tsusp(3, ts_out);
      begin
        #1;
        mid_fb = f_b(3);
        mid_ts = t_susp(3);
      end
    join
    if (ts_out != 16 || mid_fb != 9003 || mid_ts != 6003)
      $fatal(1, "Suspended $unit task must not leak scope into concurrent top calls");
    $display("TEST_PASS");
    $finish;
  end
endmodule
