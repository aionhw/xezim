module top;
  logic [11:0] ML;
  int bad = 0;
  task automatic check(string what, longint got, longint want);
    if (got === want) $display("PASS %s", what);
    else begin bad++; $display("FAIL %s got=%0d want=%0d", what, got, want); end
  endtask
  class base;
    static byte BB [2][2];
  endclass
  class c extends base;
    typedef byte b_t;
    static byte SB [2][2];
    static byte S1 [2];
    static byte S3 [2][2][2];
    static logic [3:0] SL [2][2];
    static logic signed [3:0] SN [2];
    static shortint SS [2][3];
    static byte SR [2][2];
    static b_t ST [2][2];
    static task automatic setb(output byte b); b = -3; endtask
    static function void g();
      SB[1][0] = -3; S1[1] = -3; S3[1][1][0] = -3; SL[0][1] = 5'h1d; SS[1][2] = -3; SN[1] = -3;
      SR[0][0] = 2.7; ST[1][1] = -3;
      check("2d_sum", SB[1][0] + ML, 509);
      check("1d_sum", S1[1] + ML, 509);
      check("3d_sum", S3[1][1][0] + ML, 509);
      check("2d_int_sum", SB[1][0] + 12'h100, 509);
      check("2d_signed", SB[1][0] + 1, -2);
      check("2d_cmp", SB[1][0] > ML, 0);
      check("2d_bits", $bits(SB[1][0]), 8);
      check("logic4_trunc", SL[0][1], 13);
      check("logic4_sum", SL[0][1] + ML, 269);
      check("signed4_sum", SN[1] + ML, 269);
      check("short_sum16", 16'(SS[1][2] + ML), 253);
      check("real_round", SR[0][0], 3);
      check("typedef_sum", ST[1][1] + ML, 509);
      SB[0][1] = -3; SB[0][1] += 1; SB[1][1] = 127; SB[1][1]++;
      check("compound", SB[0][1], -2);
      check("incr_wrap", SB[1][1], -128);
      setb(SB[0][0]); setb(S1[0]);
      check("out_arg_2d", SB[0][0] + ML, 509);
      check("out_arg_1d", S1[0] + ML, 509);
      BB[1][0] = -3;
      check("inherited", BB[1][0] + ML, 509);
      foreach (SS[i, j]) SS[i][j] = -i - j - 1;
      check("foreach", 16'(SS[1][1] + ML), 253);
    endfunction
    function void ig();
      SB[1][0] = -5; this.S1[0] = -5;
      check("inst_method_2d", SB[1][0] + ML, 507);
      check("inst_method_1d", S1[0] + ML, 507);
    endfunction
    static task automatic nb();
      SB[1][1] <= -13; S1[1] <= -13; S3[1][1][1] <= -13;
      #1;
      check("nba_task_2d", SB[1][1] + ML, 499);
      check("nba_task_1d", S1[1] + ML, 499);
      check("nba_task_3d", S3[1][1][1] + ML, 499);
    endtask
  endclass
  class p #(int W = 8);
    static logic signed [W-1:0] S [2][2];
    static logic signed [W-1:0] S1 [2];
    static function longint f(); S[1][0] = -3; S1[1] = -3; return S[1][0] + ML; endfunction
    static function longint f1(); return S1[1] + ML; endfunction
  endclass
  class q #(type T = byte);
    static T S [2][2];
    static T S1 [2];
    static function longint f(); S[1][0] = -3; S1[1] = -3; return S[1][0] + ML; endfunction
    static function longint f1(); return S1[1] + ML; endfunction
  endclass
  initial begin
    c o;
    ML = 12'h100;
    c::g();
    c::SB[1][1] = -7; c::S1[1] = -7; c::S3[0][0][0] = -7;
    check("module_2d", c::SB[1][1] + ML, 505);
    check("module_1d", c::S1[1] + ML, 505);
    check("module_3d", c::S3[0][0][0] + ML, 505);
    o = new;
    o.ig();
    o.SB[0][0] = -9; o.S1[1] = -9;
    check("handle_2d", o.SB[0][0] + ML, 503);
    check("handle_1d", o.S1[1] + ML, 503);
    c::SB[0][1] <= -11; c::S1[0] <= -11; c::S3[0][0][1] <= -11;
    #1;
    check("nba_2d", c::SB[0][1] + ML, 501);
    check("nba_1d", c::S1[0] + ML, 501);
    check("nba_3d", c::S3[0][0][1] + ML, 501);
    c::nb();
    check("value_param_2d", p#()::f(), 509);
    check("value_param_1d", p#()::f1(), 509);
    check("value_param_w4_2d", p#(4)::f(), 269);
    check("value_param_w4_1d", p#(4)::f1(), 269);
    check("type_param_2d", q#()::f(), 509);
    check("type_param_1d", q#()::f1(), 509);
    check("type_param_short_2d", q#(shortint)::f(), 65789);
    check("type_param_short_1d", q#(shortint)::f1(), 65789);
    check("type_param_uint_2d", q#(int unsigned)::f(), 64'd4294967549);
    if (bad == 0) $display("PASS all checks");
    else $display("FAIL %0d checks", bad);
    $finish;
  end
endmodule
