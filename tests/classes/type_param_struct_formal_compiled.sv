// §8.25, §7.2, §13.5.1, §13.5.2: a struct passed through a class TYPE
// parameter formal (`T t`) of a compiled, port-like `write(T t)` chain.
// Expected values match the reference simulator and are derived by hand in
// type_param_struct_formal_compiled.rs.
package tpsf;
  typedef struct packed { logic [7:0] a; logic [15:0] b; } pk_t;
  typedef struct { int a; logic [11:0] b; } up_t;
  typedef struct { int id; real v; real w; } rl_t;
  typedef struct { int k; up_t in; int arr [3]; } nest_t;

  virtual class sub_if #(type T = int);
    pure virtual function void write(T t);
  endclass

  // An analysis-port shape: hand the formal to every subscriber (a
  // virtual call), and through a bare call to a method of the class.
  class port #(type T = int);
    sub_if #(T) subs[$];
    function void write(T t);
      for (int i = 0; i < subs.size(); i++) subs[i].write(t);
    endfunction
    function void write_twice(T t);
      write(t);
      write(t);
    endfunction
  endclass

  // An analysis-imp shape: hand the formal to a typed implementation's
  // non-virtual method.
  class imp #(type T = int, type IMP = int) extends sub_if #(T);
    IMP m_imp;
    function new(IMP i); m_imp = i; endfunction
    virtual function void write(T t);
      m_imp.write_x(t);
    endfunction
  endclass

  // `inout` and `ref` callees write the forwarded formal back.
  class bumper #(type T = int);
    int n;
    virtual function void bump_io(inout T t); t.a += 1; n++; endfunction
    virtual function void bump_ref(ref T t); t.a += 10; n++; endfunction
    virtual function void see(T t); n += t.a; endfunction
  endclass
  class fwd #(type T = int);
    bumper #(T) b;
    function void go(T t);
      for (int i = 0; i < 2; i++) begin
        b.bump_io(t);
        b.bump_ref(t);
        b.see(t);
      end
    endfunction
  endclass
endpackage

module top;
  import tpsf::*;

  class pk_sink;
    int n; int sum_a; int sum_b;
    function void write_x(pk_t t); n++; sum_a += t.a; sum_b += t.b; endfunction
  endclass
  class up_sink;
    int n; int sum_a; int sum_b;
    function void write_x(up_t t);
      n++; sum_a += t.a; sum_b += t.b;
      t.a = -1;  // its own copy: no other subscriber sees this
    endfunction
  endclass
  class rl_sink;
    int n; int sum_id; real sum_v; real sum_w;
    function void write_x(rl_t t); n++; sum_id += t.id; sum_v += t.v; sum_w += t.w; endfunction
  endclass
  class nest_sink;
    int n; int sum;
    function void write_x(nest_t t);
      n++; sum += t.k + t.in.a + t.in.b + t.arr[0] + t.arr[1] + t.arr[2];
    endfunction
  endclass

  int fails = 0;
  task automatic check(string what, bit ok);
    if (!ok) begin
      fails++;
      $display("TAG_FAIL %s", what);
    end
  endtask

  initial begin
    port #(pk_t) pp = new;   pk_sink ps = new;   imp #(pk_t, pk_sink) pi = new(ps);
    port #(up_t) up = new;   up_sink us = new;   imp #(up_t, up_sink) ui = new(us);
    port #(rl_t) rp = new;   rl_sink rs = new;   imp #(rl_t, rl_sink) ri = new(rs);
    port #(nest_t) np = new; nest_sink ns = new; imp #(nest_t, nest_sink) ni = new(ns);
    fwd #(up_t) f = new;
    pk_t pk; up_t uv; rl_t rv; nest_t nv;
    int caller = 0;
    f.b = new;
    pp.subs.push_back(pi); pp.subs.push_back(pi);
    up.subs.push_back(ui); up.subs.push_back(ui);
    rp.subs.push_back(ri); rp.subs.push_back(ri);
    np.subs.push_back(ni); np.subs.push_back(ni);
    // Many calls, so every method clears the compile tier.
    for (int i = 1; i <= 2000; i++) begin
      pk.a = i[7:0]; pk.b = 16'(3 * i);
      uv.a = i; uv.b = 12'(i + 7);
      rv.id = i; rv.v = i * 0.5; rv.w = -0.25;
      nv.k = i; nv.in.a = 2 * i; nv.in.b = 12'(5);
      nv.arr[0] = 1; nv.arr[1] = 2; nv.arr[2] = i;
      pp.write(pk);
      up.write_twice(uv);
      rp.write(rv);
      np.write(nv);
      f.go(uv);
      if (uv.a != i) caller++;  // the caller's struct is never written
    end
    $display("pk n=%0d sum_a=%0d sum_b=%0d", ps.n, ps.sum_a, ps.sum_b);
    $display("up n=%0d sum_a=%0d sum_b=%0d", us.n, us.sum_a, us.sum_b);
    $display("rl n=%0d sum_id=%0d sum_v=%0.2f sum_w=%0.2f", rs.n, rs.sum_id, rs.sum_v, rs.sum_w);
    $display("nest n=%0d sum=%0d", ns.n, ns.sum);
    $display("bump n=%0d caller=%0d", f.b.n, caller);
    check("packed", ps.n == 4000 && ps.sum_a == 500432 && ps.sum_b == 12006000);
    check("unpacked", us.n == 8000 && us.sum_a == 8004000 && us.sum_b == 8060000);
    check("reals", rs.n == 4000 && rs.sum_id == 4002000
                   && rs.sum_v == 2001000.0 && rs.sum_w == -1000.0);
    check("nested", ns.n == 4000 && ns.sum == 16040000);
    check("inout_ref", f.b.n == 4076000);
    check("caller", caller == 0);
    if (fails == 0) $display("TAG_PASS");
  end
endmodule
