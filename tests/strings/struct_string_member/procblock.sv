// §6.16, §7.2: a `string` member of an unpacked struct KEEPS its whole text
// when the struct is declared INSIDE a procedural block (an `initial` block,
// with no call frame). The struct's member leaves live in the name-keyed
// signal copy (no table slot — see the change note of issue #1653), so none
// of the stores of the module-scope path reach them; a text longer than the
// 1024-bit placeholder of the dynamic type was cut to its last 128
// characters. One PASS or FAIL line per check.
//
//   xezim --no-cache --simulate -s top procblock.sv
module top;
  typedef struct { string name; int id; int size; } rec_t;
  string s;
  int total = 0, fails = 0;

  function automatic void check(string what, string got);
    total++;
    if (got == s) $display("PASS %s", what);
    else begin
      fails++;
      $display("FAIL %s: %0d characters read back, %0d expected", what, got.len(), s.len());
    end
  endfunction
  function automatic void check_bool(string what, bit ok);
    total++;
    if (ok) $display("PASS %s", what);
    else begin
      fails++;
      $display("FAIL %s", what);
    end
  endfunction
  function automatic rec_t make(string p); rec_t r; r.name = p; r.id = 3; return r; endfunction
  function automatic string take(rec_t a);  return a.name; endfunction

  initial begin
    rec_t t, u, fa[2], q[$];      // all declared INSIDE the procedural block
    s = {"head.", {31{"abcd"}}, "xy"};   // 131 characters
    t.name = s;                   check("procedural_block_member", t.name);
    t = '{s, 1, 2};               check("procedural_block_assignment_pattern", t.name);
    u = t;                        check("procedural_block_copy", u.name);
    q.push_back(t); q[0].name = s; check("procedural_block_queue_element", q[0].name);
    fa[1].name = s;               check("procedural_block_fixed_element", fa[1].name);
    u = make(s);                  check("procedural_block_by_value_result", u.name);
    check("procedural_block_take_by_value", take(t));
    u = t;                        check_bool("procedural_block_compare_equal", u == t);
    $display("SUMMARY %0d of %0d checks failed", fails, total);
    $finish;
  end
endmodule