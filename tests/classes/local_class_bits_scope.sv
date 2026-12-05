// IEEE 1800-2023 §20.6.2, §11.4.14.1, §6.21, §9.3.2: `$bits` and a stream of a
// local read the local the running subroutine or block declares. A same-named
// local of another type in another task, function, method or an enclosing
// block (a forked child's parent) is a different variable: an `int payload`
// is 32 bits even where another `payload` is a class handle, whose object
// (`int f; byte g;`) streams 40 bits.
class pkt_c; int f; byte g; endclass
class m_c;
  function int ma(); int payload; payload = 1; return $bits(payload); endfunction
  function int mb(); pkt_c payload; payload = new; return $bits(payload); endfunction
endclass
module top;
  task automatic ta(output int o); int payload; o = $bits(payload); endtask
  task automatic tb(output int o); pkt_c payload; payload = new; o = $bits(payload); endtask
  function automatic int fa(); int payload; return $bits(payload); endfunction
  function automatic int fb(); pkt_c payload = new; return $bits(payload); endfunction
  task static ts(output int o); int payload; o = $bits(payload); endtask
  task automatic tf(output int o1, output int o2);
    int payload;
    fork begin
      pkt_c payload = new;
      o2 = $bits(payload);
    end join
    o1 = $bits(payload);
  endtask
  task automatic tg(output int o1, output int o2);
    pkt_c payload = new;
    fork begin
      int payload;
      o2 = $bits(payload);
    end join
    o1 = $bits(payload);
  endtask
  task automatic ti(output bit [31:0] o);
    int payload = 32'h01020304;
    o = {>>{payload}};
  endtask
  initial begin
    m_c m = new;
    int a, b;
    bit [31:0] s;
    tb(a); ta(b); $display("T|tasks %0d %0d", a, b);
    a = fb(); b = fa(); $display("T|functions %0d %0d", a, b);
    a = m.mb(); b = m.ma(); $display("T|methods %0d %0d", a, b);
    ts(a); $display("T|static task %0d", a);
    tf(a, b); $display("T|fork child class %0d %0d", a, b);
    tg(a, b); $display("T|fork child int %0d %0d", a, b);
    ti(s); $display("T|stream %h", s);
    tb(a); ta(b); $display("T|tasks again %0d %0d", a, b);
  end
endmodule
