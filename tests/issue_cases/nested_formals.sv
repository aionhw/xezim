// IEEE 1800-2023 §§7.10, 11.6, 13.5.1, 23.9 (#3223, #3226, #3227).
package p;
  class pk; bit [15:0] sd = 2; endclass
  class line; byte unsigned o[$]; endclass
  function automatic void fill(ref byte unsigned q[$]); q.push_back(1); endfunction
  class gen;
    static function void run();
      line l = new;
      fill(l.o);
    endfunction
  endclass
endpackage

class pair;
  bit hi, r;
  function void set(bit [1:0] w); {hi,r} = w; endfunction
endclass
class user;
  function void run(pair o);
    int r = 5;
    o.set(2'b10);
    if (!o.hi || o.r || r != 5) $display("FAIL width");
  endfunction
endclass

module top;
  import p::*;
  function automatic int count_q(int a[2][$]);
    int count = a[0].size() + a[1].size();
    a[0].push_back(4);
    return count;
  endfunction
  function automatic int count_d(int a[2][]);
    return a[0].size() + a[1].size();
  endfunction
  task automatic run();
    line l;
    pk q[$], x;
    x = new;
    q.push_back(x);
    gen::run();
    q[$].sd = 7;
    if (q[$].sd != 7 || x.sd != 7) $display("FAIL nested ref");
  endtask
  initial begin
    automatic int q[2][$], d[2][];
    automatic pair o = new;
    automatic user u = new;
    q[0] = '{1,2}; q[1] = '{3};
    d[0] = '{1,2}; d[1] = '{3};
    if (count_q(q) != 3 || q[0].size() != 2) $display("FAIL queues");
    if (count_d(d) != 3) $display("FAIL arrays");
    u.run(o);
    run();
    $display("DONE");
  end
endmodule
