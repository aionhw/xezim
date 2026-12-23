// §12.7, §12.8: a `break` or `continue` of an outer loop, followed in that
// loop's body by a nested loop with constant bounds, which the compiler
// unrolls. The jump leaves or restarts the outer loop, not the subroutine.
module top;
  int visits;
  logic [7:0] mem [4];
  function automatic logic [7:0] f_continue(input logic [7:0] b, input int n);
    logic [7:0] v;
    v = 0;
    for (int i = 0; i < n; i++) begin
      if (i == 1) continue;
      for (int j = 0; j < 3; j++) v[7:4] = b[7:4] + 4'(i + j);
      v[3:0] = v[3:0] + 4'd1;
    end
    return v;
  endfunction
  function automatic logic [7:0] f_break(input logic [7:0] b, input int n);
    logic [7:0] v;
    v = b;
    for (int i = 0; i < 8; i++) begin
      if (i == n) break;
      for (int j = 0; j < 2; j++) v[j*4 +: 4] = v[j*4 +: 4] + 4'(i);
      for (int j = 3; j >= 0; j--) v[j] = v[j] ^ b[7 - j];
    end
    return v;
  endfunction
  // Both jumps, and unrolled loops before, between and after them.
  function automatic int f_both(input int n);
    int s;
    s = 0;
    for (int i = 0; i < 10; i++) begin
      for (int j = 0; j < 2; j++) begin s[31:16] = s[31:16] + 16'd1; end
      if (i[0]) continue;
      for (int j = 0; j < 3; j++) begin s[15:0] = s[15:0] + 16'(i); end
      if (i >= n) break;
      for (int j = 0; j < 3; j++) begin s[15:0] = s[15:0] + 16'd100; end
    end
    return s;
  endfunction
  function automatic int f_forever(input int n);
    int s, i;
    s = 0;
    i = 0;
    forever begin
      i++;
      if (i > n) break;
      if (i == 2) continue;
      for (int j = 0; j < 4; j++) begin s[7:0] = s[7:0] + 8'(i * j); end
    end
    return s + i * 1000;
  endfunction
  function automatic int f_while(input int n);
    int s, i;
    s = 0;
    i = 0;
    while (i < n) begin
      i++;
      if (i == 2) continue;
      for (int j = 0; j < 4; j++) begin s[7:0] = s[7:0] + 8'(i + j); end
    end
    return s;
  endfunction
  // Three levels: the middle loop's jump, and the outer one's.
  function automatic int f_nested(input int n);
    int s;
    s = 0;
    for (int i = 0; i < n; i++) begin
      if (i == 2) continue;
      for (int k = 0; k < n; k++) begin
        if (k == i) break;
        for (int j = 0; j < 2; j++) begin s[7:0] = s[7:0] + 8'd1; end
        if (k == 1) continue;
        s = s + 256;
      end
      for (int j = 0; j < 2; j++) begin s[31:24] = s[31:24] + 8'd1; end
    end
    return s;
  endfunction
  // Restarting this body would count a visit again and end by itself.
  function automatic int f_visits(input int n);
    visits = visits + 1;
    for (int i = 0; i < n; i++) begin
      if (visits < 3) continue;
      for (int j = 0; j < 4; j++) begin mem[j] = 8'(visits + i + j); end
    end
    return visits;
  endfunction
  class C;
    int t;
    function int run(int n);
      t = 0;
      for (int i = 0; i < n; i++) begin
        if (i == 1) continue;
        for (int j = 0; j < 3; j++) begin t[7:0] = t[7:0] + 8'(i + j); end
        if (i == 3) break;
      end
      return t;
    endfunction
    task go(input int n, output int r);
      r = 0;
      for (int i = 0; i < n; i++) begin
        if (i == 1) continue;
        for (int j = 0; j < 3; j++) begin r[15:8] = r[15:8] + 8'(i + 1); end
      end
    endtask
  endclass
  logic [7:0] b = 8'h35;
  int n = 0;
  wire [7:0] w_continue = f_continue(b, n);
  wire [7:0] w_break = f_break(b, n);
  int c_both;
  always_comb c_both = f_both(n);
  initial begin
    C c;
    int r, seen;
    c = new;
    foreach (mem[i]) mem[i] = 0;
    for (n = 0; n < 5; n++) begin
      b = b * 3 + 8'h11;
      visits = n;
      #1;
      c.go(n, r);
      seen = f_visits(n);
      $display("T%0d %h %h %h %h | %h %h %h | %h %h %h %h | %0d %h%h%h%h | %h %h", n,
               f_continue(b, n), f_break(b, n), w_continue, w_break, f_both(n), c_both,
               f_forever(n), f_while(n), f_nested(n), f_nested(n + 3), f_forever(n + 7),
               seen, mem[0], mem[1], mem[2], mem[3], c.run(n + 1), r);
    end
    $finish;
  end
endmodule
