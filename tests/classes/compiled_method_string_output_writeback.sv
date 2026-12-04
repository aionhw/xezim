// §6.16, §13.5.2: a string written back through an output, inout or ref
// formal into a string local of a compiled method keeps its whole text.
typedef string name_t;
typedef enum logic [3:0] {RED = 1, GREEN = 9} color_t;
class pbox #(type T = int);
  function void get(output T v, input T src);
    v = src;
  endfunction
endclass
class server;
  function void name_out(output string nm);
    nm = "a_rather_long_name";
  endfunction
  task name_task(output string nm);
    nm = "task_long_name";
  endtask
  function void name_io(inout string nm);
    nm = {nm, "_appended_tail"};
  endfunction
  function void name_ref(ref string nm);
    nm = {nm, "_by_ref_tail"};
  endfunction
  function void two_out(output string a, output int n, output string b);
    a = "first_output_string";
    n = 42;
    b = "second_output_string";
  endfunction
  function string ret_and_out(output string nm);
    nm = "out_of_function_with_result";
    return "result_text_long";
  endfunction
  static function void s_out(output string nm);
    nm = "static_method_output";
  endfunction
  function void td_out(output name_t nm);
    nm = "typedef_string_output";
  endfunction
  function void mixed(inout string s, output color_t c, ref int n);
    s = {s, "-mixed-tail"};
    c = GREEN;
    n = n + 100;
  endfunction
  function void int_out(output int v);
    v = 32'h1234_5678;
  endfunction
  function void via_loop();
    string nm;
    nm = "x";
    for (int i = 0; i < 1; i++) begin
      name_out(nm);
      $display("T|loop [%s] %0d", nm, nm.len());
    end
  endfunction
  function void via_output();
    string nm;
    nm = "x";
    name_out(nm);
    $display("T|output [%s] %0d", nm, nm.len());
  endfunction
  task via_task();
    string nm;
    nm = "y";
    name_task(nm);
    $display("T|task [%s]", nm);
  endtask
  function void via_inout_ref();
    string nm;
    nm = "z";
    name_io(nm);
    $display("T|inout [%s]", nm);
    name_ref(nm);
    $display("T|ref [%s]", nm);
  endfunction
  function void via_two();
    string a, b;
    int n;
    a = "q";
    b = "";
    two_out(a, n, b);
    $display("T|two [%s] %0d [%s]", a, n, b);
  endfunction
  function void via_ret();
    string nm, r;
    nm = "w";
    r = ret_and_out(nm);
    $display("T|ret [%s] [%s]", nm, r);
  endfunction
  function void via_static();
    string nm;
    nm = "v";
    s_out(nm);
    $display("T|static [%s]", nm);
  endfunction
  function void via_this();
    string nm;
    nm = "u";
    this.name_out(nm);
    $display("T|this [%s]", nm);
  endfunction
  function void via_other(server o);
    string nm;
    nm = "t";
    o.name_out(nm);
    $display("T|other [%s]", nm);
  endfunction
  function void via_typedef();
    name_t nm;
    nm = "s";
    td_out(nm);
    $display("T|typedef [%s]", nm);
  endfunction
  function void via_param(pbox#(string) p);
    string nm;
    nm = "p";
    p.get(nm, "type_parameter_string");
    $display("T|param [%s]", nm);
  endfunction
  function void via_typedef_param(pbox#(name_t) p);
    string nm;
    nm = "k";
    p.get(nm, "typedef_bound_parameter");
    $display("T|tdparam [%s]", nm);
  endfunction
  function void via_mixed();
    string nm;
    color_t c;
    int n;
    nm = "m";
    c = RED;
    n = 1;
    mixed(nm, c, n);
    $display("T|mixed [%s] %s %0d", nm, c.name(), n);
  endfunction
  task via_shrink();
    string nm;
    nm = "a_very_very_long_initial_value";
    name_task(nm);
    $display("T|shrink [%s] %0d", nm, nm.len());
  endtask
  function void via_narrow();
    logic [7:0] narrow;
    int_out(narrow);
    $display("T|narrow %h", narrow);
  endfunction
endclass
class derived extends server;
  function void via_super();
    string nm;
    nm = "s";
    super.name_out(nm);
    $display("T|super [%s]", nm);
  endfunction
endclass
module top;
  server s = new();
  derived d = new();
  pbox #(string) ps = new();
  pbox #(name_t) pt = new();
  initial begin
    repeat (2) begin
      s.via_loop();
      s.via_output();
      s.via_task();
      s.via_inout_ref();
      s.via_two();
      s.via_ret();
      s.via_static();
      s.via_this();
      s.via_other(s);
      s.via_typedef();
      s.via_param(ps);
      s.via_typedef_param(pt);
      s.via_mixed();
      s.via_shrink();
      s.via_narrow();
      d.via_super();
    end
    $finish;
  end
endmodule
