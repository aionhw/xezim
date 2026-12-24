// §6.11.1, §13.5: a register that held a 2-state packed local earlier in a
// block keeps no 2-state mark when an inlined task's 4-state formal is
// bound to it later, so the formal keeps its x and z. The register comes
// back when a `case` or `if` arm ends (the next arm starts from the same
// register) or when the inlining of a function is abandoned (`late`
// declares an array with an initializer, which declines compilation).
module top;
  typedef struct packed { bit [3:0] h; bit [3:0] l; } bs_t;
  typedef struct packed { logic [3:0] h; logic [3:0] l; } fs_t;
  task automatic tk(input fs_t x, input fs_t y, input fs_t z, output logic [23:0] o);
    o = {x, y, z};
  endtask
  task automatic tk6(input fs_t x, input fs_t y, input fs_t z, input fs_t w, input fs_t v,
                     input fs_t u, output logic [47:0] o);
    o = {x, y, z, w, v, u};
  endtask
  function automatic int two(input int a);
    bs_t t0, t1, t2, t3, t4, t5;
    t0 = a; t1 = t0; t2 = t1; t3 = t2 ^ 3; t4 = t3; t5 = t4 + 1;
    return t5;
  endfunction
  function automatic int late(input int a, input int b);
    bs_t t0, t1, t2;
    int s;
    t0 = a; t1 = t0 ^ 1; t2 = t1 ^ 2; s = t2 + b;
    begin
      int q [2] = '{1, 2};
      s += q[a[0]];
    end
    return s;
  endfunction
  reg [7:0] a, b;
  reg [1:0] s;
  reg clk = 0;
  int r, r2, r3;
  logic [23:0] o, o3;
  logic [47:0] o4, o5;
  logic [7:0] w;
  // The locals of one case arm, then a task in another.
  always @(posedge clk) begin
    case (s)
      0: begin r = two(5) + two(7); o = 0; end
      1: tk(a, b, a, o);
      2: begin
        automatic bs_t u0, u1, u2, u3, u4, u5;
        u0 = a; u1 = u0; u2 = u1; u3 = u2; u4 = u3; u5 = u4; r = u5;
        tk(b, a, b, o);
      end
      default: tk(b, b, a, o);
    endcase
  end
  // The same with if and else.
  always @(posedge clk) begin
    if (s[0]) begin
      automatic bs_t v0, v1, v2, v3;
      v0 = b; v1 = v0; v2 = v1; v3 = v2; w = v3;
      tk(a, a, b, o3);
    end else begin
      tk(a, b, b, o3);
      w = b;
    end
  end
  // An abandoned inlining, then a task.
  always @(posedge clk) begin
    r2 = late(5, 3);
    tk6(a, b, a, b, a, b, o4);
  end
  always @(posedge clk) begin
    r3 = late(1, 2) + late(3, 4);
    tk6(b, a, b, a, b, a, o5);
  end
  initial begin
    a = 8'b1x0z_01x1;
    b = 8'bzx10_x0z1;
    for (int i = 0; i < 4; i++) begin
      s = 2'(i);
      #1 clk = 1;
      #1 clk = 0;
      #1;
      $display("T|%0d r %0d o %b o3 %b w %b", s, r, o, o3, w);
      $display("T|%0d r2 %0d r3 %0d o4 %b o5 %b", s, r2, r3, o4, o5);
      a = {a[6:0], a[7]};
      b = {b[0], b[7:1]};
    end
    $finish;
  end
endmodule
