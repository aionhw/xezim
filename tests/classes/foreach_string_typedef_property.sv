// `foreach` over a string class property that is declared through a typedef of `string`, or typed by a type
// parameter bound to `string`, walks its characters too (IEEE 1800-2023 sections 12.7.3, 6.16, 6.18, 8.25).
// This design needs two changes: one that makes the loop walk a string property reached through a handle at all,
// and one that makes a property declared through a typedef of `string`, or typed by a type parameter bound to
// `string`, a string property. One PASS or FAIL line per check.
//
//   xezim --no-cache --simulate -s top typedef_properties.sv
`define CK(TAG, COND) if (COND) $display("PASS %s", TAG); else $display("FAIL %s", TAG);
typedef string name_t;
class Plain;  string s = "hello"; endclass
class Alias;  name_t s = "hello"; endclass
class Param #(type T = string);
  T s;
  function new(); s = "hello"; endfunction
  function int count_this(); int n = 0; foreach (this.s[i]) n++; return n; endfunction
endclass
module top;
  Plain p = new; Alias a = new; Param #(string) q = new;
  int n, sum;
  initial begin
    n = 0; foreach (p.s[i]) n++;                      `CK("plain_count", n == 5)
    n = 0; foreach (a.s[i]) n++;                      `CK("typedef_count", n == 5)
    n = 0; foreach (q.s[i]) n++;                      `CK("param_count", n == 5)
    sum = 0; foreach (a.s[i]) sum += i;               `CK("typedef_index_sum", sum == 0 + 1 + 2 + 3 + 4)
    sum = 0; foreach (q.s[i]) sum += i;               `CK("param_index_sum", sum == 0 + 1 + 2 + 3 + 4)
    `CK("param_method_count", q.count_this() == 5)
    n = 0; foreach (a.s[i]) begin #1; n++; end        `CK("typedef_count_with_delay", n == 5)
    n = 0; foreach (q.s[i]) begin #1; n++; end        `CK("param_count_with_delay", n == 5)
    $finish;
  end
endmodule
