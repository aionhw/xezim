// A character select of a module-level string (`ms[i]`, IEEE 1800-2023 6.16.3, Table 6-9) is the byte at
// that position.  The select must read the same in a loop body, a clocked block, a combinational block and a
// function body as it does in a straight-line statement.  PASS/FAIL per check.
`define CK(TAG, COND) if (COND) $display("PASS %s", TAG); else $display("FAIL %s", TAG);
package pk; string ps = "pq"; endpackage
module sub;
  string ms = "xyz";
  int s2, s3;
  logic [7:0] ms2 = 8'b0000_0110;
  initial begin
    s2 = 0; for (int i = 0; i < ms.len(); i++) s2 += ms[i];
    `CK("sub_loop", s2 == 363)
    s3 = 0; for (int i = 0; i < 8; i++) s3 += ms2[i];
    `CK("sub_vector_leaf_name", s3 == 2)
  end
endmodule
// Neighbouring shapes: the character as an index, a function and a task reading it, a delay in the loop body,
// the string changing while the loop runs, a clocked block with a loop.
module neigh;
  string ms = "abc";
  int hist [26];
  int sum, k, r;
  logic clk = 0;
  int ff_sum;
  function automatic int at(int i); return ms[i]; endfunction
  function automatic int total(); int t = 0; for (int i = 0; i < ms.len(); i++) t += at(i); return t; endfunction
  task automatic slow_sum(output int t);
    t = 0;
    for (int i = 0; i < ms.len(); i++) begin #1; t += ms[i]; end
  endtask
  always @(posedge clk) begin
    ff_sum = 0;
    for (int i = 0; i < ms.len(); i++) ff_sum += ms[i];
  end
  initial begin
    // index an array by the character
    foreach (hist[i]) hist[i] = 0;
    for (int i = 0; i < ms.len(); i++) hist[ms[i] - "a"]++;
    `CK("char_as_index", hist[0] == 1 && hist[1] == 1 && hist[2] == 1 && hist[3] == 0)
    // a function reading the string by an argument
    `CK("function_arg_index", at(1) == 98)
    `CK("function_loop_calls", total() == 294)
    // a task with a delay in the loop body
    slow_sum(r); `CK("task_delay_loop", r == 294)
    // the string changes while the loop runs
    sum = 0; for (int i = 0; i < 3; i++) begin sum += ms[i]; if (i == 0) ms = "xyz"; end
    `CK("string_changes_in_loop", sum == 97 + 121 + 122)
    ms = "abc";
    // last character, and a loop that stops at a match
    `CK("last_char", ms[ms.len() - 1] == "c")
    k = 0; while (k < 10 && ms[k] != "c") k++; `CK("while_until_match", k == 2)
    // a clocked block with a loop
    #1 clk = 1; #1;
    `CK("always_loop", ff_sum == 294)
    // the character compared with a string literal and with an int
    sum = 0; for (int i = 0; i < 3; i++) if (ms[i] == "a" || ms[i] == 99) sum++; `CK("two_compares", sum == 2)
    // putc then read in a loop
    ms.putc(1, "Z"); sum = 0; for (int i = 0; i < 3; i++) sum += ms[i]; `CK("after_putc", sum == 97 + 90 + 99)
  end
endmodule
module top;
  string ms = "abc";
  string ms2;
  string sa[2];
  int sum, k, n, r;
  byte b;
  logic clk = 0;
  int cs_comb, cs_ff;
  sub u();
  neigh nb();
  // combinational and clocked blocks over a module string
  always_comb cs_comb = ms[2];
  always @(posedge clk) cs_ff <= ms[0];
  function automatic int shadow();
    int ms = 5;
    int t = 0;
    for (int i = 0; i < 8; i++) t += ms[i];
    return t;
  endfunction
  function automatic int fsum();
    int t = 0;
    for (int i = 0; i < ms.len(); i++) t += ms[i];
    return t;
  endfunction
  initial begin
    ms2 = "wxyz"; sa[0] = "de"; sa[1] = "fg";
    #1;
    // straight line
    r = ms[1]; `CK("straight", r == 98)
    r = u.ms[1]; `CK("straight_hier_string", r == 121)
    // for loops
    sum = 0; for (int i = 0; i < ms.len(); i++) sum += ms[i];            `CK("for_pluseq", sum == 294)
    sum = 0; for (int i = 0; i < ms.len(); i++) sum = sum + ms[i];       `CK("for_plus", sum == 294)
    sum = 0; for (int i = 0; i < 3; i++) sum += ms[i];                   `CK("for_const_bound", sum == 294)
    sum = 0; for (int i = 0; i < 3; i++) begin r = ms[i]; sum += r; end  `CK("for_via_temp", sum == 294)
    sum = 0; for (int i = 0; i < 2; i++) for (int j = 0; j < 3; j++) sum += ms[j]; `CK("for_nested", sum == 588)
    sum = 0; for (int i = 0; i < 3; i++) sum += ms[2 - i] * (i + 1);     `CK("for_expr_index", sum == 99 + 98 * 2 + 97 * 3)
    sum = 0; for (int i = 0; i < ms.len(); i++) if (ms[i] == "b") sum++; `CK("for_compare_lit", sum == 1)
    sum = 0; for (int i = 0; i < ms.len(); i++) if (ms[i] > 97) sum++;   `CK("for_compare_int", sum == 2)
    sum = 0; for (int i = 0; i < ms2.len(); i++) sum += ms2[i];          `CK("for_second_string", sum == 119 + 120 + 121 + 122)
    sum = 0; for (int i = 0; i < ms.len(); i++) sum += ms[i] - "a";      `CK("for_minus_lit", sum == 3)
    sum = 0; for (int i = 0; i < 3; i++) sum += pk::ps[i % 2];           `CK("for_pkg_string", sum == 112 + 113 + 112)
    sum = 0; for (int i = 0; i < 3; i++) sum += u.ms[i];                 `CK("for_hier_string", sum == 120 + 121 + 122)
    sum = 0; for (int i = 0; i < 3; i++) sum += ms[i + 5];               `CK("for_out_of_range", sum == 0)
    // other loop forms
    sum = 0; k = 0; while (k < 3) begin sum += ms[k]; k++; end           `CK("while", sum == 294)
    sum = 0; k = 0; do begin sum += ms[k]; k++; end while (k < 3);       `CK("do_while", sum == 294)
    sum = 0; k = 0; repeat (3) begin sum += ms[k]; k++; end              `CK("repeat", sum == 294)
    sum = 0; foreach (ms[i]) sum += ms[i];                               `CK("foreach", sum == 294)
    // the value is a byte
    b = 0; for (int i = 0; i < 3; i++) b += ms[i];                       `CK("byte_accumulate", b == 8'(294))
    n = 0; for (int i = 0; i < 3; i++) n = n * 256 + ms[i];              `CK("for_shift_pack", n == 24'h616263)
    // a local named like the string keeps its bit select; an array of strings keeps its elements
    `CK("local_shadow", shadow() == 2)
    n = 0; for (int i = 0; i < 2; i++) n += sa[i].len();                 `CK("string_array_len", n == 4)
    // a select against a literal, either side, against another select; bounded loops, so a regression fails the check
    sum = 0; for (int i = 0; i < 3; i++) if ("b" == ms[i]) sum++;            `CK("for_literal_left", sum == 1)
    sum = 0; for (int i = 0; i < 3; i++) if (ms[i] != "b") sum++;            `CK("for_neq_lit", sum == 2)
    sum = 0; for (int i = 0; i < 3; i++) if (ms[i] < "b") sum++;             `CK("for_lt_lit", sum == 1)
    sum = 0; for (int i = 0; i < 3; i++) for (int j = 0; j < 3; j++) if (ms[i] == ms[j]) sum++; `CK("for_select_eq_select", sum == 3)
    k = 0; while (k < 10 && ms[k] != "c") k++;                              `CK("while_neq_lit", k == 2)
    k = 0; do k++; while (k < 10 && ms[k - 1] != "c");                      `CK("do_while_neq_lit", k == 3)
    // inside a function
    `CK("function_loop", fsum() == 294)
    // a loop that reads the string after it changes
    ms = "ABCD"; sum = 0; for (int i = 0; i < ms.len(); i++) sum += ms[i]; `CK("for_after_write", sum == 65 + 66 + 67 + 68)
    ms = "abc";
    // processes that read the select
    `CK("always_comb", cs_comb == 99)
    #1 clk = 1; #1;
    `CK("always_ff",  cs_ff == 97)
    #20 $finish;
  end
endmodule
