//! WP-4 regression tests (R-C1, R-C3, R-C4):
//! - R-C1: `type(this)` evaluates to the lexical enclosing class (with its
//!   concrete specialization), not the dynamic derived class; a class-scoped
//!   typedef (`typedef type(this) self_t`) unrolls to the aliased class type.
//! - R-C3: a static method call through a typedef naming a second package's
//!   class keeps its package qualifier, so it does not collide with a locally
//!   shadowed class of the same name.
//! - R-C4: named parameter args `#(.K(7))` and named constructor args
//!   `::new(.a(1))` bind in a typed constructor call.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100_000)
        .unwrap_or_else(|e| panic!("simulate failed: {e}"))
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

#[test]
fn type_this_identity_and_class_scoped_typedef_rc1() {
    let out = lines(
        r#"
module t;
  class tree_node;
    typedef type(this) self_t;
  endclass
  class B;
    function bit is_b(); return type(this) == type(B); endfunction
  endclass
  class D extends B;
    function bit also_b(); return type(this) == type(B); endfunction
  endclass
  class Stack #(type T = int);
    function bit is_byte(); return type(this) == type(Stack#(byte)); endfunction
  endclass
  D d = new; Stack #(int) si = new;
  initial begin
    $display("T|%0d %0d %0d %0d",
             type(tree_node::self_t) == type(tree_node),
             d.is_b(), d.also_b(), si.is_byte());
  end
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|1 1 0 0")),
        "type(this)/typedef identity wrong: {out:?} (expect T|1 1 0 0: self_type_unrolled=1, d.is_b()=1, d.also_b()=0, si.is_byte()=0)"
    );
}

#[test]
fn static_method_via_second_package_class_typedef_rc3() {
    let out = lines(
        r#"
package pkg;
  class A; static logic signed [7:0] data = 8'd11; endclass
  class B;
    static logic signed [7:0] data = 8'd37;
    static function void add(input logic signed [7:0] step); data += step; endfunction
  endclass
endpackage
module t;
  class A; static logic signed [7:0] data = 8'd21; endclass
  typedef pkg::B other_t;
  initial begin
    other_t::add(8'd3);
    $display("T|%0d %0d", other_t::data, A::data);
  end
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|40 21")),
        "static method via typedef of 2nd-package class wrong: {out:?} (expect T|40 21, local A::data=21 untouched)"
    );
}

#[test]
fn typed_constructor_named_params_and_args_rc4() {
    let out = lines(
        r#"
module t;
  class Base;
    int v = 1;
    virtual function int id(); return 1; endfunction
  endclass
  class Ext #(int K = 2) extends Base;
    function new(int a = 0); v = a + K; endfunction
    virtual function int id(); return 10 + K; endfunction
  endclass
  Base b = Ext#(.K(7))::new(.a(1));
  initial $display("T|%0d %0d", b.id(), b.v);
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|17 8")),
        "typed ctor named params/args wrong: {out:?} (expect T|17 8, id()=17 v=8)"
    );
}