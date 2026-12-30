`ifndef SVTEST_DEFS_SVH
  `define SVTEST_DEFS_SVH
  `define SVTEST_INIT int failures; failures = 0;
  `define SVTEST_CHECK(expr, msg) \
    if (!(expr)) begin failures++; $display("FAIL @%0t : %s", $time, msg); end
  `define C(id, e, x) \
    if ((e) !== (x)) begin failures++; $display("FAIL %s: got %h (expected %h)", id, (e), x); end
  `define SVTEST_PASSFAIL \
    if (failures == 0) $display("TEST_PASS"); \
    else begin $display("TEST_FAIL count=%0d", failures); $fatal(1); end
`endif
// Xezim bug #3067: inside a class parameterized by TYPE parameters, every
// width that depends on the parameter must bind to the specialization's
// argument, not to the parameter's default (or to nothing): property ranges
// (`logic [$bits(TD)-1:0] last`), method locals (`logic [$bits(TD)-1:0] r;`),
// formals (`logic [$bits(TD)-1:0] a, b`), return-type ranges
// (`function logic [$bits(TD):0] carry`), localparams
// (`localparam int N = $bits(TD)`), $clog2/$bits expressions, part-selects on
// such locals/formals, and the same through inheritance
// (`child #(T) extends model #(T, byte)`).  Set 1 and Set 2 are the
// reporter's original classes; Set 3 adds width-binding probes: $bits of a
// param-sized property, $bits of a formal typed by a type parameter,
// $bits(TD) returned from a method, and a static localparam read through
// the specialized class scope (`model #(half_t, byte)::N`).
package pk;
  typedef logic signed [15:0] half_t;
  typedef logic signed [7:0]  byte_t;

  // -------------------------
  // Set 1 classes
  // -------------------------
  class model #(type TD = byte, type T1 = byte);
    localparam int N = $bits(TD);
    logic [$bits(TD)-1:0] last;

    function TD add(T1 a, T1 b);
      logic signed [$bits(TD)-1:0] r;
      r = $signed(a) + $signed(b);
      last = r;
      return r;
    endfunction

    function TD mulh(TD a, TD b);
      logic signed [2*$bits(TD)-1:0] p;
      p = a * b;
      return p[2*$bits(TD)-1:$bits(TD)];
    endfunction

    function int shift(int by);
      logic [$clog2($bits(TD))-1:0] n;
      n = by;
      return n;
    endfunction

    function int both(int x);
      logic [$bits(TD)+$bits(T1)-1:0] r;
      r = x;
      return r;
    endfunction

    function logic [$bits(TD):0] carry(logic [$bits(TD)-1:0] a, b);
      return a + b;
    endfunction

    function int by_name(TD a);
      logic [N-1:0] r;
      r = a;
      return r;
    endfunction

    function int nb();
      return $bits(TD);
    endfunction

    function int bits_arg(T1 a);
      return $bits(a);
    endfunction
  endclass

  class child #(type T = byte) extends model #(T, byte);
    function int low(T a);
      logic [$bits(T)/2-1:0] r;
      r = a;
      return r;
    endfunction
  endclass

  // -------------------------
  // Set 2 classes
  // -------------------------
  function automatic logic signed [63:0] round_off(logic signed [63:0] v, int unsigned d);
    return v >>> d;
  endfunction

  class alu #(type TD = byte_t, type T2 = byte_t, type T1 = byte_t);
    function logic carry(T2 a, T1 b);
      logic [$bits(T2):0] d;
      d = $unsigned(a) + $unsigned(b);
      carry = d[$bits(T2)];
    endfunction

    function logic most_negative(T2 a);
      return a[$bits(T2)-1] == 1 && !(|a[$bits(T2)-2:0]);
    endfunction

    function TD sat_add(T2 a, T1 b);
      logic signed [$bits(TD):0] d;
      d = $signed(a) + $signed(b);
      sat_add = d;
      if (d[$bits(TD):$bits(TD)-1] == 2'b01) begin
        sat_add = '1;
        sat_add[$bits(TD)-1] = 1'b0;
      end else if (d[$bits(TD):$bits(TD)-1] == 2'b10) begin
        sat_add = '0;
        sat_add[$bits(TD)-1] = 1'b1;
      end
    endfunction

    function TD clip(int x);
      logic signed [$bits(TD)*2:0] d;
      d = x;
      clip = d[$bits(clip)*2-1:$bits(TD)];
    endfunction

    function TD smul(T2 a, T1 b);
      logic signed [$bits(TD)*2-1:0] d;
      d = $signed(a) * $signed(b);
      d = round_off(d, $bits(TD)-1);
      return d[$bits(TD)-1:0];
    endfunction

    function int size_of_local();
      logic [$bits(TD)*2:0] d;
      return $bits(d);
    endfunction
  endclass
endpackage

module tb_issue_3067;
  import pk::*;

  model #(half_t, byte)           h = new;
  child #(half_t)                 c = new;
  alu   #(half_t, half_t, half_t) a = new;

  initial begin : main
    `SVTEST_INIT

    // -------------------------
    // Set 1 checks
    // -------------------------
    `C("S1_1", h.add(100, 100), 16'sd200)
    `C("S1_2", h.last, 16'h00c8)
    h.last = '1;
    `C("S1_3", h.last, 16'hffff)
    `C("S1_4", h.mulh(16'sh4000, 16'sh0010), 16'sh0004)
    `C("S1_5", h.shift(28), 12)
    `C("S1_6", h.both(32'h12345678), 32'h00345678)
    `C("S1_7", h.carry(16'hffff, 16'h0001), 17'h10000)
    `C("S1_8", h.by_name(16'sh2bcd), 32'h00002bcd)
    `C("S1_9", c.add(100, 100), 16'sd200)
    `C("S1_10", c.low(16'shabcd), 32'h000000cd)

    // -------------------------
    // Set 2 checks
    // -------------------------
    `C("S2_1", a.carry(16'shffff, 16'sh0001), 1'b1)
    `C("S2_2", a.carry(16'sh0fff, 16'sh0001), 1'b0)
    `C("S2_3", a.most_negative(16'sh8000), 1'b1)
    `C("S2_4", a.most_negative(16'sh8001), 1'b0)
    `C("S2_5", a.most_negative(16'sh0080), 1'b0)
    `C("S2_6", a.sat_add(16'sh7000, 16'sh7000), 16'sh7fff)
    `C("S2_7", a.sat_add(16'sh9000, 16'sh9000), 16'sh8000)
    `C("S2_8", a.sat_add(16'sh0100, 16'sh0023), 16'sh0123)
    `C("S2_9", a.clip(32'h12345678), 16'sh1234)
    `C("S2_10", a.smul(16'sh4000, 16'sh4000), 16'sh2000)
    `C("S2_11", a.size_of_local(), 33)

    // -------------------------
    // Set 3 checks (width-binding probes)
    // -------------------------
    `C("S3_1", $bits(half_t), 16)
    `C("S3_2", $bits(h.last), 16)
    `C("S3_3", h.nb(), 16)
    `C("S3_4", h.bits_arg(8'hff), 8)
    `C("S3_5", model #(half_t, byte)::N, 16)

    `SVTEST_PASSFAIL
    $finish;
  end
endmodule
