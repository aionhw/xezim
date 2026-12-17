//! §8.25 / §7.2 / §13.5.2: a struct argument of a class TYPE parameter,
//! forwarded from a compiled method body to a virtual method.
//!
//! An unpacked struct is stored member-wise. A method of `src#(xt)` whose
//! formal is declared `T t` was admitted for compilation with `t` as one
//! register, so the body saw none of its members: every `s[i].take(t)` in a
//! loop (which is what gets the method compiled) delivered `a=0 v=0`. This
//! is exactly `uvm_analysis_port#(T)::write`, which loops over its imps, so
//! every subscriber of an analysis port of a struct received zeros. The
//! same body outside a loop, or in a class that is not parameterised, was
//! right; so is the interpreter (`XEZIM_COMPILE_METHODS=0`).

use xezim::simulate;

fn u(sim: &xezim::compiler::Simulator, n: &str) -> u64 {
    sim.get_signal(n)
        .or_else(|| sim.get_signal(&format!("tb.{}", n)))
        .unwrap_or_else(|| panic!("signal not found: {}", n))
        .to_u64()
        .unwrap_or_else(|| panic!("{} not u64-able", n))
}

#[test]
fn struct_type_param_formal_forwarded_in_loops() {
    const SRC: &str = "package p;
  typedef struct { int a; real v; } xt;
  virtual class base #(type T = int);
    pure virtual function void take(T t);
  endclass
  class sink extends base #(xt);
    int bad = 0;
    int n = 0;
    virtual function void take(xt t);
      n++;
      if (t.a != 5 || t.v != 2.5) bad++;
    endfunction
  endclass
  class src #(type T = int);
    base #(T) s[$];
    function void fwd_foreach(T t); foreach (s[i]) s[i].take(t); endfunction
    function void fwd_for(T t); for (int i = 0; i < s.size(); i++) s[i].take(t); endfunction
    function void fwd_repeat(T t); repeat (1) s[0].take(t); endfunction
    function void fwd_local(T t); T u; u = t; foreach (s[i]) s[i].take(u); endfunction
    function void fwd_idx(T t); s[0].take(t); endfunction
  endclass
  class src_plain;
    base #(xt) s[$];
    function void fwd_foreach(xt t); foreach (s[i]) s[i].take(t); endfunction
  endclass
endpackage

module tb;
  import p::*;
  int bad = 0;
  int n = 0;
  initial begin
    src #(xt) x = new;
    src_plain y = new;
    sink k = new;
    xt t;
    t.a = 5;
    t.v = 2.5;
    x.s.push_back(k);
    y.s.push_back(k);
    // Many calls, so every method reaches the compile tier.
    repeat (50) begin
      x.fwd_foreach(t);
      x.fwd_for(t);
      x.fwd_repeat(t);
      x.fwd_local(t);
      x.fwd_idx(t);
      y.fwd_foreach(t);
    end
    bad = k.bad;
    n = k.n;
  end
endmodule
";
    let sim = simulate(SRC, 100).expect("simulate failed");
    assert_eq!(u(&sim, "n"), 300, "every forward must reach the sink");
    assert_eq!(
        u(&sim, "bad"),
        0,
        "a struct passed as a type-parameter formal must arrive with its members"
    );
}
