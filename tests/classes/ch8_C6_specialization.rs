//! IEEE 1800-2023 Chapter 8 — Parameterized Classes & Specialization
//! Completeness (Wave 3, Item C6). Six regressions:
//!
//! 1. Inheritance over substituted `extends T` (`G#(G#(P))` upcast to
//!    `G#(P)`; a class extending a module `parameter type`).
//! 2. Dependent vector type argument in `extends`
//!    (`scaled #(N) extends box #(bit [N-1:0])` → `$bits` = N).
//! 3. Out-of-block `extern` method `ClassName::TypeParam` (§8.25.1)
//!    resolves to the active specialization's type-parameter width.
//! 4. Parameterized multi-dimensional unpacked arrays with a `real` type
//!    parameter preserve real element storage (`2.5` not `3`).
//! 5. Typedef/type-parameter base with a shadowed collection gets a
//!    per-object collection (distinct storage per instance).
//! 6. Method-local `typedef` binds type parameters by width and does not
//!    leak into sibling methods / enclosing scopes.

use xezim::simulate;

fn u(sim: &xezim::compiler::Simulator, n: &str) -> u64 {
    sim.get_signal(n)
        .or_else(|| sim.get_signal(&format!("top.{}", n)))
        .unwrap_or_else(|| panic!("signal not found: {}", n))
        .to_u64()
        .unwrap_or_else(|| panic!("{} not u64-able", n))
}

#[test]
fn substituted_extends_t_upcast() {
    let src = r#"
class P;
  int x = 1;
endclass
class G #(type T = P) extends T;
  int y = 2;
endclass
module top;
  G#(P) b;
  G#(G#(P)) d = new;
  int x;
  initial begin
    b = d;            // upcast G#(G#(P)) -> G#(P)
    x = b.x;
  end
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(u(&sim, "x"), 1, "nested-spec upcast must keep inherited member");
}

#[test]
fn class_extends_module_type_param() {
    let src = r#"
class B;
  function int f(); return 42; endfunction
endclass
module sub #(parameter type T = B);
  class D extends T; endclass
  D d = new;
  B b;
  initial begin
    b = d;
    top.got = b.f();
  end
endmodule
module top;
  sub #(B) s();
  int got;
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(
        u(&sim, "got"),
        42,
        "class extending a module type parameter must get the base class"
    );
}

#[test]
fn dependent_vector_extends_arg_width() {
    let src = r#"
class box #(type T = bit);
  T v;
  function int w(); return $bits(v); endfunction
endclass
class scaled #(int N = 2) extends box #(bit [N-1:0]); endclass
module top;
  scaled #(6) s6 = new;
  int w;
  initial begin
    w = s6.w();       // must be N = 6, not 1
  end
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(u(&sim, "w"), 6, "$bits over extends vector arg must equal N");
}

#[test]
fn extern_class_type_param_resolution() {
    let src = r#"
class scaler #(int K = 2, type W = byte);
  extern static function int w_bits();
endclass
function int scaler::w_bits();
  return $bits(scaler::W);   // §8.25.1: active specialization's W (byte=8)
endfunction
module top;
  int w;
  initial begin
    w = scaler#()::w_bits();
  end
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(
        u(&sim, "w"),
        8,
        "extern method ClassName::TypeParam must use the active specialization's W"
    );
}

#[test]
fn real_type_param_nd_array_storage() {
    let src = r#"
class Matrix #(type T = int, int R = 2, int C = 2);
  T data[R][C];
  function void set(int r, int c, T v); data[r][c] = v; endfunction
  function T get(int r, int c); return data[r][c]; endfunction
endclass
module top;
  Matrix #(real, 2, 4) mr = new;
  int ok;
  initial begin
    mr.set(1, 3, 2.5);
    ok = (mr.get(1, 3) == 2.5);
  end
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(
        u(&sim, "ok"),
        1,
        "real type-param element storage must keep the fractional part"
    );
}

#[test]
fn type_param_base_shadowed_collection_distinct_per_object() {
    let src = r#"
class B;
  int q[$];
  function void push_b(int v); q.push_back(v); endfunction
  function int size_b(); return q.size(); endfunction
endclass
class E #(type b_t = B) extends b_t;
  int q[$];
endclass
module top;
  E #(B) e1 = new;
  E #(B) e2 = new;
  int e1a, e2a, len1, len2, b1, b2;
  initial begin
    e1.q.push_back(10);
    e2.q.push_back(20);
    e1.push_b(100);
    e2.push_b(200);
    e1a = e1.q[0]; e2a = e2.q[0];
    len1 = e1.q.size(); len2 = e2.q.size();
    b1 = e1.size_b(); b2 = e2.size_b();
  end
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(u(&sim, "e1a"), 10);
    assert_eq!(u(&sim, "e2a"), 20);
    assert_eq!(u(&sim, "len1"), 1);
    assert_eq!(u(&sim, "len2"), 1);
    assert_eq!(u(&sim, "b1"), 1, "base collection distinct per object");
    assert_eq!(u(&sim, "b2"), 1, "base collection distinct per object");
}

#[test]
fn method_local_typedef_binds_type_param() {
    let src = r#"
class C #(type T = logic [7:0]);
  function int foo();
    typedef T t;
    t v;
    v = '1;
    return $bits(v);
  endfunction
endclass
module top;
  C #(logic [15:0]) c16 = new;
  C #(logic [7:0]) c8 = new;
  int w16, w8;
  initial begin
    w16 = c16.foo();
    w8 = c8.foo();
  end
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(u(&sim, "w16"), 16, "method-local typedef T must take T's width");
    assert_eq!(u(&sim, "w8"), 8);
}

#[test]
fn method_local_typedef_does_not_leak() {
    let src = r#"
typedef logic [7:0] t;
class C;
  function int foo();
    typedef logic [15:0] t;
    t v;
    return $bits(v);
  endfunction
  function int bar();
    t v;              // must see the module's 8-bit t
    return $bits(v);
  endfunction
endclass
module top;
  C c = new;
  int wf, wb;
  initial begin
    wf = c.foo();
    wb = c.bar();
  end
endmodule
"#;
    let sim = simulate(src, 50).expect("simulate failed");
    assert_eq!(u(&sim, "wf"), 16, "method-local t is 16-bit inside foo");
    assert_eq!(
        u(&sim, "wb"),
        8,
        "method-local typedef must not leak into sibling method bar"
    );
}