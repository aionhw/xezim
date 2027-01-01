// A static local with a 2-state type drops x and z at every write (IEEE 1800-2017 §6.3.1, §6.11.2),
// with an initializer or without one, in a task and in a function.
module top;
  typedef bit [31:0] word_t;
  typedef struct packed { bit [15:0] a; bit [15:0] b; } pair_t;
  logic [31:0] x = 32'hxxxz1234;
  logic [319:0] wide = {200'bx, 120'h5678};
  bit [31:0] shared;
  int bad = 0;

  function automatic void row(string what, logic [319:0] got, logic [319:0] want);
    if (got !== want) begin bad++; $display("%s: %h, expected %h", what, got, want); end
  endfunction

  task t_bit; static bit [31:0] r = 1; r = x; row("bit vector", r, 32'h1234); endtask
  task t_wide; static bit [319:0] r = 1; #1 r = wide; row("wide, after a delay", r, 320'h5678); endtask
  task t_int; static int r = 1; r = x; row("int", r, 32'h1234); endtask
  task t_byte; static byte r = 1; r = 8'hx7; row("byte", r, 8'h07); endtask
  task t_typedef; static word_t r = 1; r = x; row("typedef", r, 32'h1234); endtask
  task t_struct; static pair_t r = 1; r = x; row("packed struct", r, 32'h1234); r.a = 'x; row("its member", r, 32'h1234); endtask
  task t_select; static bit [31:0] r = '1; r[7:0] = 8'hx3; r[31] = 1'bz; row("selects", r, 32'h7fffff03); endtask
  task t_compound; static bit [31:0] r = 1; r += x; row("compound", r, 0); endtask
  task give(output logic [31:0] v); v = x; endtask
  task t_output; static bit [31:0] r = 1; give(r); row("actual of an output", r, 32'h1234); endtask
  task t_kept; static bit [31:0] r = 0; row("kept between calls", r, r === 0 ? 0 : 32'h1234); r = x; endtask
  task t_plain; static bit [31:0] r; r = x; row("no initializer", r, 32'h1234); endtask
  task t_logic; static logic [31:0] r = 1; r = x; row("logic keeps x", r, 32'hxxxz1234); endtask
  task automatic t_automatic; bit [31:0] r = 1; r = x; row("automatic", r, 32'h1234); endtask
  function void f_static; static bit [31:0] r = 1; r = x; row("function", r, 32'h1234); endfunction
  task t_nested; if (bad >= 0) begin static bit [31:0] r = 1; r = x; row("nested block", r, 32'h1234); end endtask
  task t_loop; static bit [31:0] r = 1; for (int i = 0; i < 3; i++) begin r = x; if (r === 32'h1234) continue; row("loop", r, 32'h1234); end endtask

  // A member of a struct with a 4-state member, and locals of an initial block.
  typedef struct packed { bit [15:0] a; logic [15:0] b; } mixed_t;
  task t_mixed; static mixed_t r = 1; r.a = 16'hxx12; r.b = 16'hxx34; row("mixed struct", r, 32'h0012xx34); endtask
  initial begin
    static pair_t s = '1; automatic pair_t a = '1; static mixed_t m = '1;
    repeat (40) begin s = '1; s.a = 16'hxx12; row("member, static in initial", s, 32'h0012ffff); end
    a.b[7:0] = 8'hx3; row("member select, automatic in initial", a, 32'hffffff03);
    m.b = 16'hxx34; row("4-state member in initial", m, 32'hffffxx34);
  end

  // 4-state class properties with the names of 2-state module variables.
  bit [31:0] p = '1;
  pair_t q = '1;
  bit [31:0] n = '1;
  task t_n; static bit [31:0] n = 1; n = x; row("static named like a property", n, 32'h1234); endtask
  class holder;
    logic [31:0] n;
    logic [31:0] p;
    mixed_t q;
    function void run();
      n = x; row("property named like a static", n, 32'hxxxz1234);
      p = '1; p[7:0] = 8'hx3; row("property select", p, 32'hffffffx3);
      q = '1; q.b = 16'hxx34; row("property member", q, 32'hffffxx34);
      q.b[15:12] = 4'hz; row("property member select", q, 32'hffffzx34);
    endfunction
  endclass
  holder h = new;

  // The same name is a 4-state module variable elsewhere.
  logic [31:0] r;
  task t_module; r = x; row("module variable", r, 32'hxxxz1234); endtask

  initial begin
    repeat (40) begin
      t_bit; t_wide; t_int; t_byte; t_typedef; t_struct; t_select; t_compound; t_output; t_kept;
      t_plain; t_logic; t_automatic; f_static; t_nested; t_loop; t_mixed; t_n; h.run(); t_module;
    end
    row("module variables left alone", {n, p, q}, '1 >> 224);
    $display("wrong: %0d", bad);
    $finish;
  end
endmodule
