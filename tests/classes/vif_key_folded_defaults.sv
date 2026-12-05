// §6.20.2, §6.22.1, §25.9: two virtual interface types are the same type
// when their interface and parameter values are the same, whether a value is
// written as a sized or based literal, left to a default that reads a type
// parameter (`W = $bits(T) + A`), or left to a real parameter's default that
// reads another (`S = R * 2.0`). A class specialized with such a type is one
// specialization, so its static array is shared. Expected values are the
// reference simulator's.
package tab;
  class db #(type T = int);
    static T slot[string];
    static function void set(string name, T v); slot[name] = v; endfunction
    static function bit has(string name); return slot.exists(name); endfunction
  endclass
endpackage
interface tw_if #(int A = 1, parameter type T = int, int W = $bits(T) + A);
endinterface
interface lit_if #(int N = 2, int M = N + 1);
endinterface
interface rl_if #(parameter real R = 1.5, parameter real S = R * 2.0);
endinterface
interface vb_if #(parameter type T = logic [7:0], int W = $bits(T) * 2);
endinterface
typedef bit [4:0] b5_t;
module top;
  int checked = 0, failed = 0;
  task automatic check(string name, bit got, bit want);
    checked++;
    if (got === want) $display("PASS %s", name);
    else begin
      failed++;
      $display("FAIL %s: expected %0d, got %0d", name, want, got);
    end
  endtask
  tw_if #(.A(2)) tw ();
  tw_if #(.A(3), .T(byte)) twb ();
  lit_if #(.N(4)) lit ();
  rl_if #(.R(3.0)) rl ();
  rl_if rl0 ();
  vb_if vb ();
  vb_if #(.T(b5_t)) vb5 ();
  initial begin
    tab::db#(virtual tw_if #(.A(2)))::set("tw", tw);
    tab::db#(virtual tw_if #(.A(3), .T(byte)))::set("twb", twb);
    tab::db#(virtual lit_if #(.N(4)))::set("lit", lit);
    tab::db#(virtual rl_if #(.R(3.0)))::set("rl", rl);
    tab::db#(virtual rl_if)::set("rl0", rl0);
    tab::db#(virtual vb_if)::set("vb", vb);
    tab::db#(virtual vb_if #(.T(b5_t)))::set("vb5", vb5);
    #1;
    check("type parameter spelled out", tab::db#(virtual tw_if #(.A(2), .T(int)))::has("tw"), 1);
    check("W = $bits(T) + A spelled out as 34", tab::db#(virtual tw_if #(.A(2), .W(34)))::has("tw"), 1);
    check("every parameter by position", tab::db#(virtual tw_if #(2, int, 34))::has("tw"), 1);
    check("another type parameter is another type", tab::db#(virtual tw_if #(.A(2), .T(byte)))::has("tw"), 0);
    check("W of a byte T spelled out as 11", tab::db#(virtual tw_if #(.A(3), .T(byte), .W(11)))::has("twb"), 1);
    check("W of an int T is another type", tab::db#(virtual tw_if #(.A(3), .T(byte), .W(35)))::has("twb"), 0);
    check("W of a vector T", tab::db#(virtual vb_if #(.W(16)))::has("vb"), 1);
    check("vector T spelled out", tab::db#(virtual vb_if #(.T(logic [7:0]), .W(16)))::has("vb"), 1);
    check("W of a typedef T", tab::db#(virtual vb_if #(.T(b5_t), .W(10)))::has("vb5"), 1);
    check("sized literal argument, N = 32'd4", tab::db#(virtual lit_if #(.N(32'd4)))::has("lit"), 1);
    check("binary literal argument", tab::db#(virtual lit_if #(.N(4'b0100)))::has("lit"), 1);
    check("unsized based literal argument", tab::db#(virtual lit_if #(.N('h4)))::has("lit"), 1);
    check("signed literal and a sized dependent value", tab::db#(virtual lit_if #(.N(32'sd4), .M(3'd5)))::has("lit"), 1);
    check("N = 4 and M = 5 spelled out", tab::db#(virtual lit_if #(.N(4), .M(5)))::has("lit"), 1);
    check("another dependent value is another type", tab::db#(virtual lit_if #(.N(4), .M(6)))::has("lit"), 0);
    check("real parameter and its dependent default spelled out",
          tab::db#(virtual rl_if #(.R(3.0), .S(6.0)))::has("rl"), 1);
    check("integer literal for a real parameter", tab::db#(virtual rl_if #(.R(3)))::has("rl"), 1);
    check("integer literal for the dependent real parameter",
          tab::db#(virtual rl_if #(.R(3.0), .S(6)))::has("rl"), 1);
    check("exponent form of the real value", tab::db#(virtual rl_if #(.R(30e-1)))::has("rl"), 1);
    check("real default spelled out", tab::db#(virtual rl_if #(.R(1.5)))::has("rl0"), 1);
    check("both real defaults spelled out", tab::db#(virtual rl_if #(.R(1.5), .S(3.0)))::has("rl0"), 1);
    check("another dependent real value is another type",
          tab::db#(virtual rl_if #(.R(3.0), .S(6.5)))::has("rl"), 0);
    check("another real value is another type", tab::db#(virtual rl_if #(.R(2.0)))::has("rl"), 0);
    if (failed == 0) $display("SUMMARY all %0d checks passed", checked);
    else $display("SUMMARY %0d of %0d checks failed", failed, checked);
    $finish;
  end
endmodule
