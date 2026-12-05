// Non-blocking writes to a `string` member of an unpacked struct keep the whole text
// (IEEE 1800-2023 sections 6.16, 7.2 and 10.4.2), as struct_string_member.sv does for
// blocking writes. One PASS or FAIL line per check. Writes to elements of dynamically
// sized arrays are illegal in a non-blocking assignment (10.4.2), so only a static
// variable and a class property are written.
//
//   xezim --no-cache --simulate -s top struct_string_member_nba.sv
//
// One reference simulator rejects any non-blocking assignment to a string ("Dynamic
// type in non-blocking assignment"); the other accepts this file.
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

  class holder_c;
    rec_t one;
    task set_one_nba(string p); one.name <= p; endtask
  endclass

  rec_t v;
  holder_c h;

  initial begin
    s = {"head.", {31{"abcd"}}, "xy"};
    v.name <= s;                    #1 check("nba_variable", v.name);
    h = new;
    h.one.name <= s;                #1 check("nba_class_property_outside", h.one.name);
    h.one.name = "";
    h.set_one_nba(s);               #1 check("nba_class_property_in_method", h.one.name);
    $display("SUMMARY %0d of %0d checks failed", fails, total);
    $finish;
  end
endmodule
