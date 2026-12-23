// §26.3: a bare name in a package function's body names that package's
// parameter when the body does not declare it, and `P::f` names P's own f.
package pk;
  typedef logic [5:0] atop_t;
  typedef logic [1:0] burst_t;
  typedef logic [3:0] cache_t;
  typedef logic [7:0] len_t;
  localparam burst_t BURST_INCR = 2'b01;
  localparam burst_t BURST_WRAP = 2'b10;
  localparam cache_t CACHE_MODIFIABLE = 4'b0010;
  function automatic logic modifiable(cache_t cache);
    return |(cache & CACHE_MODIFIABLE);
  endfunction
endpackage
// A formal, a local and a block variable named K hide the parameter K; pv
// is a package variable.
package pl;
  localparam logic [7:0] K = 8'h40;
  logic [7:0] pv = 8'h03;
  function automatic logic [7:0] use_param(logic [7:0] a);
    return a + K;
  endfunction
  function automatic logic [7:0] hide_formal(logic [7:0] K);
    return K + 8'd1;
  endfunction
  function automatic logic [7:0] hide_local(logic [7:0] a);
    logic [7:0] K;
    K = a ^ 8'h0f;
    return K + 8'd2;
  endfunction
  function automatic logic [7:0] hide_block(logic [7:0] a);
    logic [7:0] r;
    begin
      logic [7:0] K;
      K = a + 8'd5;
      r = K;
    end
    return r ^ K;
  endfunction
  function automatic logic [7:0] read_var(logic [7:0] a);
    return a + pv;
  endfunction
  function automatic void set_pv(logic [7:0] v);
    pv = v;
  endfunction
endpackage
// p and q both declare X: q::h reads q's, and p::g reads p's X and W
// after calling it (q declares no W).
package q;
  localparam logic [7:0] X = 8'h22;
  function automatic logic [7:0] h(logic [7:0] a);
    return a ^ X;
  endfunction
endpackage
package p;
  localparam logic [7:0] X = 8'h11;
  localparam logic [7:0] W = 8'h05;
  function automatic logic [7:0] g(logic [7:0] a);
    return q::h(a) + X - W;
  endfunction
  function automatic logic [7:0] f(logic [7:0] a);
    return g(a) ^ X;
  endfunction
endpackage
// Three functions named sel: the module's and p2's are pure, q2's counts
// its calls.
package p2;
  function automatic logic [7:0] sel(logic [7:0] a);
    return a ^ 8'h3c;
  endfunction
endpackage
package q2;
  int n = 0;
  function automatic logic [7:0] sel(logic [7:0] a);
    n++;
    return a + 8'h10;
  endfunction
endpackage
module top;
  import pl::set_pv;
  logic [5:0] atop; logic [1:0] burst; logic [3:0] cache; logic [7:0] len, lim, x;
  logic o, o2, clk = 0;
  logic [7:0] a1, a2, a3, a4, a5, a6, b1, c1, c2, c3, wqo;
  function bit txn_supported(pk::atop_t atop, pk::burst_t burst, pk::cache_t cache,
      pk::len_t len, pk::len_t len_limit);
    if (len >= len_limit) begin
      return 1'b1;
    end else begin
      if (burst == pk::BURST_WRAP) return 1'b0;
      if (atop != '0 & len > 0) return 1'b0;
      if (!pk::modifiable(cache)) begin
        return (burst == pk::BURST_INCR) & (len > 16);
      end
      return 1'b1;
    end
  endfunction
  function automatic logic [7:0] sel(logic [7:0] a);
    return a + 8'd1;
  endfunction
  function automatic logic [7:0] wp(logic [7:0] a);
    return p2::sel(a) + 8'd1;
  endfunction
  function automatic logic [7:0] wq(logic [7:0] a);
    return q2::sel(a) + 8'd1;
  endfunction
  function automatic logic [7:0] wf(logic [7:0] a);
    return p::f(a) + sel(a);
  endfunction
  assign o = ~txn_supported(atop, burst, cache, len, lim);
  assign o2 = ~txn_supported('0, burst, cache, len, lim);
  assign a1 = pl::use_param(x);
  assign a2 = pl::hide_formal(x);
  assign a3 = pl::hide_local(x);
  assign a4 = pl::hide_block(x);
  assign a5 = pl::read_var(x);
  assign b1 = p::f(x);
  assign c1 = wf(x);
  assign c2 = wp(x);
  // The caller's own K is not the package's.
  always_comb begin
    logic [7:0] K;
    K = x ^ 8'h99;
    a6 = pl::use_param(K) ^ K;
  end
  always @(posedge clk) c3 <= wq(x) ^ wp(x);
  initial begin
    for (int i = 0; i < 24; i++) begin
      atop = 6'(i * 7); burst = 2'(i); cache = 4'(i * 3); len = 8'(i * 5);
      lim = 8'(40 + i); x = 8'(i * 37 + 5);
      if (i == 12) set_pv(8'h21);
      wqo = wq(x);
      wqo = wqo + wq(wqo);
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T|%0d %h | %b %b | %h %h %h %h %h %h | %h %h | %h %h %h %h %0d", i, x, o,
                  o2, a1, a2, a3, a4, a5, a6, b1, c1, c2, c3, wqo, sel(x), q2::n);
    end
    $finish;
  end
endmodule
