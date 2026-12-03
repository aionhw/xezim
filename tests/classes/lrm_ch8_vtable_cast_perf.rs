//! IEEE 1800-2023 Ch8 Phase 3 verification:
//! - O(1) Cohen's display + sorted interface ID table for `$cast` / `class_is_a`
//! - Per-`(ClassId, SpecId)` vtable dispatch & static-slot constant default arguments
//! - Contiguous `VmRegStack` across deep recursive VM calls, `ref` writeback,
//!   and direct `Value` slice passing across the VM-to-AST boundary

use xezim::simulate;

fn run_lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 500_000).expect("simulation failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn cohen_display_cast_hierarchy_interfaces_and_specializations() {
    let lines = run_lines(
        r#"
interface class IRoot;
  pure virtual function int id();
endclass
interface class ISub extends IRoot;
  pure virtual function int sub_id();
endclass
class Base;
  virtual function int tag(); return 1; endfunction
endclass
class Mid extends Base implements ISub;
  virtual function int id(); return 10; endfunction
  virtual function int sub_id(); return 20; endfunction
  virtual function int tag(); return 2; endfunction
endclass
class Leaf extends Mid;
  virtual function int tag(); return 3; endfunction
endclass
class Unrelated extends Base;
endclass

class Box #(type T = int);
  T item;
endclass

package pkg_a;
  class Item;
    int a = 1;
  endclass
endpackage

package pkg_b;
  class Item;
    int b = 2;
  endclass
endpackage

class Checker;
  static function int check_all();
    Leaf lf = new();
    Unrelated u = new();
    Base b_leaf = lf;
    Base b_unrel = u;
    Leaf d_lf;
    Mid d_mid;
    ISub i_sub;
    IRoot i_root;
    int score = 0;

    if ($cast(d_lf, b_leaf)) score += 1;
    if ($cast(d_mid, b_leaf)) score += 2;
    if ($cast(i_sub, b_leaf)) score += 4;
    if ($cast(i_root, b_leaf)) score += 8;
    if (!$cast(d_lf, b_unrel)) score += 16;
    if (!$cast(i_root, b_unrel)) score += 32;

    begin
      Box#(int) bi = new();
      Box#(string) bs;
      if (!$cast(bs, bi)) score += 64;
    end
    begin
      pkg_a::Item pa = new();
      pkg_b::Item pb;
      if (!$cast(pb, pa)) score += 128;
    end
    begin
      Unrelated u_null = null;
      if (!$cast(d_lf, u_null)) score += 256;
      if ($cast(d_lf, null)) score += 512;
    end
    return score;
  endfunction
endclass

module top;
  class AliasWrap;
    static function int check_runtime_typedef();
      typedef Leaf my_leaf_t;
      typedef Mid my_mid_t;
      Base b = new Leaf();
      my_leaf_t l;
      my_mid_t m;
      int r = 0;
      if ($cast(l, b)) r += 1;
      if ($cast(m, b)) r += 2;
      return r;
    endfunction
  endclass
  initial begin
    $display("score=%0d td=%0d",
      Checker::check_all(), AliasWrap::check_runtime_typedef());
  end
endmodule
"#,
    );
    assert_eq!(lines, vec!["score=1023 td=3"]);
}

#[test]
fn vtable_vm_calls_defaults_recursion_ref_and_vm_to_ast_values() {
    let lines = run_lines(
        r#"
class Base;
  int dyn_bias = 100;
  virtual function int add_const_def(int a = 10, int b = -3);
    return a * 100 + b;
  endfunction
  virtual function int add_dyn_def(int a = dyn_bias);
    return a;
  endfunction
  virtual function int fib(int n);
    if (n <= 1) return n;
    return fib(n - 1) + fib(n - 2);
  endfunction
  virtual function int bump_ref(ref int x, input int delta);
    x += delta;
    return x;
  endfunction
  virtual function int ast_inspect(string s, bit [95:0] wide, real rv);
    int r = (s == "") ? 1 : 2;
    if (wide == 96'h1234_5678_9abc_def0_0000_0042) r += 10;
    if (rv > 2.0 && rv < 3.0) r += 100;
    return r;
  endfunction
endclass

class Derived extends Base;
  int dyn_bias = 500;
  virtual function int add_const_def(int a = 99, int b = 7);
    return a * 100 + b + 10000;
  endfunction
  virtual function int add_dyn_def(int a = dyn_bias);
    return a + 2000;
  endfunction
  virtual function int ast_inspect(string s, bit [95:0] wide, real rv);
    string empty = "";
    int base_r = super.ast_inspect(empty, wide, rv);
    return base_r + ((s == "hi") ? 1000 : 0);
  endfunction
endclass

class Runner;
  function void exec_all();
    Derived d = new();
    Base b = d;
    int def_base_sum = 0;
    int def_der_sum = 0;
    int dyn_def_sum = 0;
    int v = 5;
    int ref_res;
    int ast_res;
    for (int i = 0; i < 64; i++) begin
      def_base_sum = b.add_const_def();
      def_der_sum = d.add_const_def();
      dyn_def_sum = b.add_dyn_def();
    end
    ref_res = b.bump_ref(v, 7);
    ast_res = d.ast_inspect("hi", 96'h1234_5678_9abc_def0_0000_0042, 2.5);
    $display("def_b=%0d def_d=%0d dyn_d=%0d fib10=%0d v=%0d ref=%0d ast=%0d",
      def_base_sum, def_der_sum, dyn_def_sum, b.fib(10), v, ref_res, ast_res);
  endfunction
endclass

module top;
  initial begin
    Runner r = new();
    r.exec_all();
  end
endmodule
"#,
    );
    assert_eq!(
        lines,
        vec!["def_b=10997 def_d=19907 dyn_d=2100 fib10=55 v=12 ref=12 ast=1111"]
    );
}
