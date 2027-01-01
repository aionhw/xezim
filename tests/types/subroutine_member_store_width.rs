//! §7.2, §23.6, §11.6.1: a subroutine that writes a member of an unpacked
//! struct variable, or a signal of an instance or interface, stores the whole
//! value of a right-hand side without an operator. A subroutine body names
//! both as a member access, and compiled code sized the right-hand side at 32
//! bits.

use super::check_output::check;

/// §10.4.1, §13.4: widths around 32 and 64, 2- and 4-state, signed, from a
/// function and a task, automatic and static, called from an `always` block.
#[test]
fn members_of_every_width_from_an_always_block() {
    check(
        r#"
module top;
  typedef struct {
    byte unsigned b; bit [31:0] w32; bit [32:0] w33; logic [35:0] w36; bit [63:0] w64;
    logic [64:0] w65; bit [129:0] w130; bit signed [35:0] s36; longint l; time t;
  } r_t;
  r_t lv, other;
  bit [129:0] src;
  bit tick;
  function automatic void run();
    lv.b = src; lv.w32 = src; lv.w33 = src; lv.w36 = src; lv.w64 = src;
  endfunction
  task run_task();
    lv.w65 = src; lv.w130 = src; lv.s36 = src; lv.l = lv.s36; lv.t = src;
  endtask
  function void run_formal(input bit [35:0] v);
    other.w36 = v; other.w64 = '1; other.w65 = 65'h1_0000_0000_0000_0001;
  endfunction
  always @(tick) if ($time > 0) begin
    run();
    run_task();
    run_formal(src[39:4]);
    $display("%h %h %h %h %h", lv.b, lv.w32, lv.w33, lv.w36, lv.w64);
    $display("%h %h %h %h %h", lv.w65, lv.w130, lv.s36, lv.l, lv.t);
    $display("%h %h %h", other.w36, other.w64, other.w65);
  end
  initial begin
    #1 src = 130'h2_fedc_ba98_7654_3211_89ab_cdef_0123_4567; tick = !tick;
    #1 src = ~src; tick = !tick;
    #1;
  end
endmodule
"#,
        &[
            "67 01234567 101234567 f01234567 89abcdef01234567",
            "189abcdef01234567 2fedcba987654321189abcdef01234567 f01234567 ffffffff01234567 89abcdef01234567",
            "ef0123456 ffffffffffffffff 10000000000000001",
            "98 fedcba98 0fedcba98 0fedcba98 76543210fedcba98",
            "076543210fedcba98 10123456789abcdee76543210fedcba98 0fedcba98 00000000fedcba98 76543210fedcba98",
            "10fedcba9 ffffffffffffffff 10000000000000001",
        ],
    );
}

/// §11.4.12: the member's width splits a concatenation target.
#[test]
fn concatenation_targets() {
    check(
        r#"
module top;
  typedef struct { bit [7:0] a; bit [35:0] m; bit [39:0] n; } r_t;
  typedef struct packed { bit [7:0] x; bit [39:0] y; } p_t;
  typedef struct { p_t p; bit k; } q_t;
  r_t lv;
  q_t q;
  bit [35:0] src;
  bit [3:0] nib;
  bit tick;
  function automatic void parts();
    {lv.m, nib} = 40'hfe_dcba_9875; $display("%h %h", lv.m, nib);
    {nib, lv.m} = 40'h12_3456_789a; $display("%h %h", nib, lv.m);
    {lv.m, lv.n} = {src, 40'hab_cdef_0123}; $display("%h %h", lv.m, lv.n);
    q.p = {8'h5a, 40'hfe_dcba_9876}; $display("%h", q.p);
  endfunction
  always @(posedge tick) parts();
  initial begin
    src = 36'h9_8765_4321;
    #1 tick = 1;
    #1;
  end
endmodule
"#,
        &[
            "fedcba987 5",
            "1 23456789a",
            "987654321 abcdef0123",
            "5afedcba9876",
        ],
    );
}

/// §11.4.1, §11.6.1: an assignment to a member used as a value is an operand of
/// the enclosing expression. It still counts as an `int` there, so operators
/// that read its width compute with enough bits, in an `always` block and in a
/// loop of an `initial` block.
#[test]
fn assignments_used_as_values() {
    check(
        r#"
module top;
  typedef struct {
    byte b; byte unsigned u; shortint h; logic [2:0] n; logic signed [35:0] w; int i; bit [63:0] d;
  } r_t;
  r_t s;
  bit tick;
  byte v;
  byte unsigned vu;
  int j;
  function automatic void values();
    j = (s.b = 32'hffff_ffff); $display("%0d %0d", j, s.b);
    j = (s.u = 8'hff); $display("%0d %0d", j, s.u);
    j = (s.i = 64'h1_ffff_fff0); $display("%0d %0d", j, s.i);
    j = (s.b = (s.h = 16'h0045)); $display("%0d %0d %0d", j, s.b, s.h);
    j = (s.i = 8'd2) + (v = 8'hf0); $display("%0d", j);
  endfunction
  function automatic void operands();
    j = (s.b = 8'd2) ** 8'd8; $display("%0d", j);
    j = ((s.u = 8'h85) ** 2) >> 1; $display("%0d", j);
    j = -5 < (s.i = 32'hffff_fffd); $display("%0d", j);
    j = (s.b = 8'h85) * (vu = 8'hf0); $display("%0d", j);
    j = {(s.b = 8'h80), 4'h3}; $display("%h", j);
    case ((s.u = 8'h85)) 133: j = 1; -123: j = 2; default: j = 3; endcase $display("%0d", j);
  endfunction
  task in_a_loop; j = (s.b = 32'hffff_ffff); operands(); endtask
  always @(posedge tick) begin values(); operands(); end
  initial begin
    #1 tick = 1;
    #1 repeat (1) in_a_loop();
  end
endmodule
"#,
        &[
            "-1 -1", "255 255", "-16 -16", "69 69 69", "-14", "256", "8844", "1", "31920",
            "00000803", "1", "256", "8844", "1", "31920", "00000803", "1",
        ],
    );
}

/// §6.12.1, §6.16, §10.7: a string member keeps its text, which was cut to
/// four characters, and a real member its fraction.
#[test]
fn string_and_real_members() {
    check(
        r#"
module top;
  typedef struct { byte b; string s; real r; longint l; } r_t;
  r_t lv, other;
  string names [2];
  bit tick;
  function automatic void text();
    lv.s = other.s; $display("%s", lv.s);
    lv.s = names[1]; $display("%s", lv.s);
    lv.s = {lv.s, " and more"}; $display("%s", lv.s);
    lv.s = names[0].substr(4, 11); $display("%s", lv.s);
    lv.s = "a literal string"; $display("%s", lv.s);
  endfunction
  function automatic void reals();
    lv.r = 0.125; $display("%f", lv.r);
    lv.r = other.r; $display("%f", lv.r);
    lv.l = other.r; $display("%0d", lv.l);
  endfunction
  always @(posedge tick) begin
    text();
    reals();
  end
  initial begin
    names[0] = "the first name"; names[1] = "the second name";
    other.s = "the other struct"; other.r = 7.0e9;
    #1 tick = 1;
    #1;
  end
endmodule
"#,
        &[
            "the other struct",
            "the second name",
            "the second name and more",
            "first na",
            "a literal string",
            "0.125000",
            "7000000000.000000",
            "7000000000",
        ],
    );
}

/// §9.2.2.2, §9.2.2.4, §13.3: from `always_comb` and `always_ff`, blocking
/// and nonblocking.
#[test]
fn members_written_from_always_comb_and_always_ff() {
    check(
        r#"
module top;
  typedef struct { bit [3:0] a; logic [99:0] m; } r_t;
  r_t c, f;
  bit [99:0] src, inverse;
  bit clk;
  function automatic void comb(); c.a = 4'h3; c.m = inverse; endfunction
  task automatic seq(); f.a <= 4'h4; f.m <= src; endtask
  always_comb comb();
  always_ff @(posedge clk) seq();
  initial begin
    src = 100'h1_2345_6789_abcd_ef01_2345_6789; inverse = ~src;
    #1 clk = 1;
    #1 $display("%h %h", c.a, c.m);
    $display("%h %h", f.a, f.m);
  end
endmodule
"#,
        &["3 edcba9876543210fedcba9876", "4 123456789abcdef0123456789"],
    );
}

/// §8.6, §13.4, §26.2: a function called often from an `initial` block, a
/// class method and a package function compile on their own after some calls.
#[test]
fn members_written_by_subroutines_called_often() {
    check(
        r#"
package pk;
  typedef struct { byte b; bit [63:0] m; string s; real r; } r_t;
  r_t pv;
  class worker;
    static function void put_static(bit [63:0] v, real r);
      pv.m = v; pv.s = $sformatf("value %h", v); pv.r = r;
    endfunction
  endclass
  function automatic void put_package(bit [63:0] v); pv.m = v; endfunction
endpackage
module top;
  import pk::*;
  r_t lv;
  class C;
    function void put(bit [63:0] v); lv.m = v; endfunction
  endclass
  C c = new;
  bit [63:0] v = 64'hfedc_ba98_7654_3210;
  real quarter;
  int bad [4];
  function automatic void put_module(); lv.m = v; lv.r = quarter; endfunction
  initial begin
    for (int i = 0; i < 100; i++) begin
      v = {v[62:0], v[63] ^ v[5]};
      quarter = v[7:0] * 0.25;
      put_module();
      if (lv.m !== v || lv.r != quarter) bad[0]++;
      c.put(~v);
      if (lv.m !== ~v) bad[1]++;
      pk::put_package(v);
      if (pv.m !== v) bad[2]++;
      worker::put_static(~v, quarter);
      if (pv.m !== ~v || pv.s != $sformatf("value %h", ~v) || pv.r != quarter) bad[3]++;
    end
    $display("%0d %0d %0d %0d", bad[0], bad[1], bad[2], bad[3]);
  end
endmodule
"#,
        &["0 0 0 0"],
    );
}

/// §6.21, §13.4, §23.9: a formal or a local hides the module's variable of its
/// name, and an instance's variable is not that of the top module.
#[test]
fn hidden_and_instance_variables() {
    check(
        r#"
module child(input bit tick, input bit [35:0] src);
  typedef struct { bit a; bit [35:0] m; } r_t;
  r_t lv;
  function automatic void run(); lv.m = src; endfunction
  always @(posedge tick) run();
endmodule
module top;
  typedef struct { bit a; bit [35:0] m; } r_t;
  typedef struct { bit a; bit [69:0] m; } w_t;
  r_t lv;
  bit [35:0] src;
  bit [69:0] got;
  bit tick;
  child u(tick, ~src);
  function automatic void local_one(); w_t lv; lv.m = {src, src[35:2]}; got = lv.m; endfunction
  function automatic void formal_one(w_t lv); lv.m = {src, src[33:0]}; got = lv.m; endfunction
  always @(posedge tick) begin
    w_t w;
    local_one(); $display("%h %h", lv.m, got);
    formal_one(w); $display("%h %h", lv.m, got);
  end
  initial begin
    lv.m = 36'h1_2345_6789; src = 36'h9_8765_4321;
    #1 tick = 1;
    #1 $display("%h %h", lv.m, u.lv.m);
  end
endmodule
"#,
        &[
            "123456789 261d950c8661d950c8",
            "123456789 261d950c8587654321",
            "123456789 6789abcde",
        ],
    );
}

/// §10.7, §11.6.1: every form of right-hand side without an operator: a literal,
/// a name, parentheses, a select at a computed index, braces, a pattern, a cast,
/// a system function, a call and a property.
#[test]
fn copies_of_every_form() {
    check(
        r#"
module top;
  typedef bit [47:0] word_t;
  typedef struct packed { bit [7:0] x; bit [39:0] y; } p_t;
  typedef struct { bit [47:0] m; p_t p; bit [39:0] n; bit [7:0] b; real r; } r_t;
  r_t o;
  class C;
    bit [47:0] w = 48'h9abc_def0_1234;
    function void put(); o.m = this.w; endfunction
  endclass
  C c = new;
  word_t w = 48'hfedc_ba98_7654, mem [3];
  bit [95:0] big = 96'h1234_5678_9abc_def0_1357_9bdf;
  bit [15:0] h = 16'habcd;
  int k = 1;
  bit tick;
  real half = 0.5;
  function automatic word_t same(word_t a); return a; endfunction
  function automatic void f0(); o.m = 48'h1357_9bdf_0246; endfunction
  function automatic void f1(); o.m = "abcdef"; endfunction
  function automatic void f2(); o.m = (w); endfunction
  function automatic void f3(); o.m = mem[k + 1]; endfunction
  function automatic void f4(); o.m = c.w; endfunction
  function automatic void f5(); o.m = big[k * 16 +: 48]; endfunction
  function automatic void f6(); o.m = {3{h}}; endfunction
  function automatic void f7(); o.p = '{x: 8'h5a, y: 40'hfe_dcba_9876}; endfunction
  function automatic void f8(); o.m = $unsigned(w); endfunction
  function automatic void f9(); o.m = 48'(c.w); endfunction
  function automatic void f10(); o.m = word_t'(w); endfunction
  function automatic void f11(); o.m = same(w); endfunction
  function automatic void f12(); {o.b, o.n} = c.w; endfunction
  function automatic void f13(); o.r = half; endfunction
  function automatic void f14(); o.p = p_t'{x: 8'ha5, y: 40'h12_3456_789a}; endfunction
  function automatic void f15(bit [39:0] v); o.p = p_t'{y: v, default: 1}; endfunction
  always @(posedge tick) begin
    f0(); $display("%h", o.m);
    f1(); $display("%h", o.m);
    f2(); $display("%h", o.m);
    f3(); $display("%h", o.m);
    f4(); $display("%h", o.m);
    f5(); $display("%h", o.m);
    f6(); $display("%h", o.m);
    f7(); $display("%h", o.p);
    f8(); $display("%h", o.m);
    f9(); $display("%h", o.m);
    f10(); $display("%h", o.m);
    f11(); $display("%h", o.m);
    f12(); $display("%h %h", o.b, o.n);
    f13(); $display("%0.2f", o.r);
    f14(); $display("%h", o.p);
    f15(40'hfe_dcba_9876); $display("%h", o.p);
  end
  always @(negedge tick) begin c.put(); $display("%h", o.m); end
  initial begin
    mem[2] = 48'h8765_4321_0fed;
    #1 tick = 1;
    #1 tick = 0;
    #1;
  end
endmodule
"#,
        &[
            "13579bdf0246",
            "616263646566",
            "fedcba987654",
            "876543210fed",
            "9abcdef01234",
            "9abcdef01357",
            "abcdabcdabcd",
            "5afedcba9876",
            "fedcba987654",
            "9abcdef01234",
            "fedcba987654",
            "fedcba987654",
            "9a bcdef01234",
            "0.50",
            "a5123456789a",
            "01fedcba9876",
            "9abcdef01234",
        ],
    );
}

/// §12.7.1, §10.7: the initialization and the step of a `for` loop store the
/// whole value too, also around a store with an operator.
#[test]
fn copies_in_a_for_loop() {
    check(
        r#"
module top;
  typedef struct { bit [7:0] b; bit [47:0] m; } r_t;
  r_t o;
  bit [47:0] v = 48'hfedc_ba98_7654, w = 48'h1357_9bdf_0246;
  bit [15:0] h = 16'habcd;
  bit tick, more;
  function automatic void loops();
    more = 1;
    for (o.m = v; more; o.m = w) begin more = 0; $display("%h", o.m); end
    $display("%h", o.m);
    more = 1;
    for (o.b = h >> 8; more; o.b = h >> 4) begin more = 0; o.m = w; $display("%h %h", o.b, o.m); end
    o.m = v; $display("%h %h", o.b, o.m);
  endfunction
  always @(posedge tick) loops();
  initial begin
    #1 tick = 1;
    #1;
  end
endmodule
"#,
        &[
            "fedcba987654",
            "13579bdf0246",
            "ab 13579bdf0246",
            "bc fedcba987654",
        ],
    );
}

/// §11.6.1, §11.8.1, §13.5: a store with an operator keeps the 32-bit context
/// beside operands whose width or sign the compiler may not know: a right shift
/// or a division into a narrow member reads bits above it, and in a wide one a
/// signed operand isn't extended in an unsigned expression, also in an argument.
#[test]
fn stores_with_an_operator_keep_their_value() {
    check(
        r#"
module top;
  typedef struct {
    bit [7:0] b; bit [15:0] h; bit signed [7:0] s; bit [47:0] m; bit [35:0] n; real d; bit [23:0] t; int i;
    bit [15:0] r; bit signed [14:0] sh; bit [32:0] e;
  } r_t;
  class C;
    bit [15:0] arr [2]; bit [15:0] q [$]; bit [15:0] h; bit [39:0] w; int i; byte unsigned ub;
    bit signed [28:0] sa [2];
  endclass
  C c = new;
  r_t o, p, q;
  bit [7:0] x = 8'hf0, low;
  bit [15:0] mem [2];
  bit signed [28:0] sm [2];
  bit [39:0] w40 = 40'h12_3456_789a;
  bit [3:0] z;
  bit k = 1, tick;
  function automatic bit [15:0] wide(); return 16'habcd; endfunction
  function automatic bit [47:0] same(bit [47:0] a); return a; endfunction
  function automatic void narrow();
    o.b = c.arr[k] >> 8; $display("%h", o.b);
    o.b = c.q[k] / 256; $display("%h", o.b);
    o.b = c.h >> 4; $display("%h", o.b);
    o.b = o.r >> 8; $display("%h", o.b);
    o.b = mem[k] >> 8; $display("%h", o.b);
    o.b = wide() >> 8; $display("%h", o.b);
    o.b = (c.arr[k] > 16'h00cd) ? 8'h5a : 8'h01; $display("%h", o.b);
    o.b = (x + c.h) >> 8; $display("%h", o.b);
    o.s = c.h >>> 8; $display("%h", o.s);
    o.b = {{1{o.sh}} >> 2, 3'd5} >> 3; $display("%h", o.b);
    {o.b, low} = c.w >> 16; $display("%h %h", o.b, low);
  endfunction
  function automatic void other();
    o.m = c.i | c.ub; $display("%h", o.m);
    o.m = same(c.i | c.ub); $display("%h", o.m);
    {z, o.n} = c.arr[k] >> 4; $display("%h %h", z, o.n);
    o.d = c.arr[k] >> 8; $display("%0.1f", o.d);
    o.d = k ? sm[k] : c.i; $display("%0.1f", o.d);
    {z, o.t} = k ? (c.sa[k] >> 5) : sm[0]; $display("%h %h", z, o.t);
    o.e = {(k ? c.sa[k] : w40), 3'd5}; $display("%h", o.e);
    o.m = $unsigned(c.arr[k]) >> 8; $display("%h", o.m);
  endfunction
  task automatic later(); p.b <= c.arr[k] >> 8; p.h <= c.w >> 24; p.n <= c.i | c.ub; p.d <= c.arr[k] >> 8; endtask
  class M;
    function void put(bit j); q.b = c.arr[j] >> 8; q.h = c.w >> 24; q.i = q.b == 8'hab; endfunction
  endclass
  M m = new;
  int good;
  always @(posedge tick) begin narrow(); other(); later(); end
  initial begin
    c.arr[1] = 16'habcd; c.q.push_back(0); c.q.push_back(16'habcd); c.h = 16'habcd; c.w = 40'h98_7654_3210;
    c.i = -5; c.ub = 8'h11; c.sa[1] = -20000; sm[1] = -13; o.r = 16'habcd; o.sh = 15'h2bcd; mem[1] = 16'habcd;
    #1 tick = 1;
    #1 $display("%h %h %h %0.1f", p.b, p.h, p.n, p.d);
    for (int j = 0; j < 40; j++) begin
      m.put(j);
      if (q.i == j % 2 && q.b == (j % 2 ? 8'hab : 8'h0) && q.h == 16'h9876) good++;
    end
    $display("%0d", good);
  end
endmodule
"#,
        &[
            "ab",
            "ab",
            "bc",
            "ab",
            "ab",
            "ab",
            "5a",
            "ac",
            "ab",
            "f3",
            "76 54",
            "0000fffffffb",
            "0000fffffffb",
            "0 000000abc",
            "171.0",
            "-13.0",
            "0 fffd8f",
            "0fffd8f05",
            "0000000000ab",
            "ab 9876 0fffffffb 171.0",
            "40",
        ],
    );
}

/// §23.6, §25.3: signals of an instance and of an interface, from a function,
/// a task and a task with delays called from `always` blocks.
#[test]
fn instance_and_interface_signals_from_always_blocks() {
    check(
        r#"
interface bus_if;
  logic [63:0] data; logic [7:0] low; string s; real r; shortreal q;
endinterface
module child;
  bit [99:0] data; bit [7:0] low; string s; real r; shortreal q;
endmodule
module top;
  bus_if bus();
  child u();
  bit [99:0] v = 100'h1_2345_6789_abcd_ef01_2345_6789, w = 100'he_dcba_9876_5432_10fe_dcba_9876;
  bit [7:0] x = 8'h11;
  bit clk;
  string text = "a longer text";
  function automatic void f();
    bus.data = v; bus.low = x; bus.s = text; bus.r = 2.75; bus.q = 2.75;
  endfunction
  task automatic t();
    u.data = v; u.low = x; u.s = {text, "!"}; u.r = 0.75; u.q = 1.5;
  endtask
  task automatic slow(input bit [99:0] a);
    #1 bus.data = a; u.data = w;
    #1 bus.data = {a[63:0]}; u.r = 3.5;
  endtask
  always @(posedge clk) begin f(); t(); end
  always begin @(negedge clk); slow(v); end
  initial begin
    #5 clk = 1;
    #1 $display("%h %h %s %f %f", bus.data, bus.low, bus.s, bus.r, bus.q);
    $display("%h %h %s %f %f", u.data, u.low, u.s, u.r, u.q);
    #5 clk = 0;
    #5 $display("%h %h %f", bus.data, u.data, u.r);
    $finish;
  end
endmodule
"#,
        &[
            "abcdef0123456789 11 a longer text 2.750000 2.750000",
            "123456789abcdef0123456789 11 a longer text! 0.750000 1.500000",
            "abcdef0123456789 edcba9876543210fedcba9876 3.500000",
        ],
    );
}

/// §23.6, §25.3, §8.6: the same signals from a function and a class method
/// that an `initial` block calls often.
#[test]
fn instance_and_interface_signals_from_subroutines_called_often() {
    check(
        r#"
interface bus_if; logic [63:0] data; string s; real r; shortreal q; endinterface
module child; bit [35:0] data; bit [7:0] low; endmodule
module top;
  bus_if bus();
  child u();
  class driver;
    function void drive(bit [63:0] v);
      bus.data = v; bus.s = $sformatf("%h", v); bus.r = 2.75; bus.q = 1.75;
    endfunction
  endclass
  driver d = new;
  bit [63:0] v = 64'hfedc_ba98_7654_3210;
  int bad [3];
  function automatic void put(bit [63:0] a);
    u.data = a; u.low = a[15:8];
  endfunction
  bit [63:0] inverse;
  real half;
  function automatic void put_bus(); bus.data = inverse; bus.r = half; endfunction
  initial begin
    for (int i = 0; i < 60; i++) begin
      v = {v[62:0], v[63] ^ v[5]};
      inverse = ~v; half = v[7:0] + 0.5;
      #1 put(v);
      if (u.data !== v[35:0] || u.low !== v[15:8]) bad[0]++;
      put_bus();
      #1 if (bus.data !== inverse || bus.r != half) bad[1]++;
      d.drive(v);
      #1 if (bus.data !== v || bus.s != $sformatf("%h", v) || bus.r != 2.75 || bus.q != 1.75) bad[2]++;
    end
    $display("%0d %0d %0d", bad[0], bad[1], bad[2]);
  end
endmodule
"#,
        &["0 0 0"],
    );
}

/// §10.4.2, §25.9, §13.3: neighbours of these stores that keep their value: a
/// nonblocking assignment, a virtual interface, a plain variable, a 32-bit
/// signal, and a task called from an `initial` block, with and without delays.
#[test]
fn neighbouring_stores_called_often() {
    check(
        r#"
interface bus_if; logic [63:0] data, vdata; real r; endinterface
module child; int w; bit [63:0] data; endmodule
module top;
  typedef struct { byte b; bit [63:0] m; string s; } r_t;
  r_t lv;
  bus_if bus();
  virtual bus_if vif = bus;
  child u();
  bit [63:0] plain, v = 64'h0123_4567_89ab_cdef;
  real plain_real;
  int bad [5];
  task automatic nonblocking(); bus.data <= v; endtask
  function automatic void through_vif(); vif.vdata = v; vif.r = 2.75; endfunction
  function automatic void variables(); plain = v; plain_real = 2.75; u.w = v; endfunction
  task automatic at_once(); lv.m = v; lv.s = "longer than four"; u.data = v; endtask
  task automatic delayed(bit [63:0] a); #1 lv.m = a; u.data = ~a; #1 lv.s = "after a delay"; endtask
  initial begin
    for (int i = 0; i < 60; i++) begin
      v = {v[62:0], v[63] ^ v[5]};
      nonblocking();
      #1 if (bus.data !== v) bad[0]++;
      through_vif();
      #1 if (bus.vdata !== v || bus.r != 2.75) bad[1]++;
      variables();
      #1 if (plain !== v || plain_real != 2.75 || u.w !== int'(v)) bad[2]++;
      at_once();
      if (lv.m !== v || lv.s != "longer than four" || u.data !== v) bad[3]++;
      delayed(~v);
      if (lv.m !== ~v || lv.s != "after a delay" || u.data !== v) bad[4]++;
    end
    $display("%0d %0d %0d %0d %0d", bad[0], bad[1], bad[2], bad[3], bad[4]);
  end
endmodule
"#,
        &["0 0 0 0 0"],
    );
}
