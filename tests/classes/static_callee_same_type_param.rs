//! §8.25, §13.5: a parameterized class static method whose signature mentions
//! its own type parameter `T` (return type `function T create()`, formal
//! `function int f(T v)`) must resolve `T` against the CALLEE's specialization,
//! not against a caller class's same-named type parameter `T`.
//!
//! While evaluating a call's actual arguments, `current_spec` already holds
//! the callee's specialization while `class_context_stack` still holds the
//! caller's class so caller-scope expressions in arguments resolve through
//! `arg_scope_caller_spec`. Resolving the callee's own return type or formal
//! types through `resolve_type_param_binding` before pushing the callee's
//! class context caused a caller's packed-vector `T` (e.g. `bit [7:0]`,
//! `bit [3:0]`) to clamp a callee's class-handle return value to 8/4 bits
//! (`handle & 0xFF`), silently aliasing an unrelated heap object, and caused a
//! caller's `real` / unsigned `T` to misclassify the callee's return
//! conversion and formal signedness.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).unwrap_or_else(|e| panic!("expected success, got: {e}"));
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn static_factory_return_handle_not_truncated_by_caller_packed_type_param() {
    // Caller `base#(T)` (with `T = bit [7:0]` / `bit [3:0]`) calls
    // `impl#(T)::type_id::create()`, where `type_id = registry#(impl#(T))`
    // declares its own `type T` and returns `T` (a class handle). Pre-allocating
    // >256 objects ensures the newly created handle ID exceeds 8 bits so any
    // truncation to `$bits(bit [7:0])` or `$bits(bit [3:0])` aliases a `dummy`
    // object or `null`.
    let src = r#"
module top;
  class dummy;
    int x;
  endclass

  typedef class impl;

  class registry #(type T=int);
    static function T create();
      T obj;
      obj = new;
      return obj;
    endfunction
  endclass

  class base #(type T=int);
    virtual function string who(); return "BASE"; endfunction
    static function base #(T) make();
      base #(T) b;
      b = impl #(T)::type_id::create();
      return b;
    endfunction
  endclass

  class impl #(type T=int) extends base #(T);
    typedef registry #(impl #(T)) type_id;
    virtual function string who(); return "IMPL"; endfunction
  endclass

  dummy d[300];
  base #(bit [7:0]) b8;
  base #(bit [3:0]) b4;
  initial begin
    for (int i = 0; i < 300; i++) d[i] = new;
    b8 = base #(bit [7:0])::make();
    b4 = base #(bit [3:0])::make();
    $display("R|%s|%s",
      b8 == null ? "NULL" : b8.who(),
      b4 == null ? "NULL" : b4.who());
  end
endmodule
"#;
    assert_eq!(lines(src), vec!["R|IMPL|IMPL"]);
}

#[test]
fn static_callee_ret_conv_and_formal_signedness_use_callee_type_param() {
    // Same-named `T` across caller and static callee:
    // 1) Callee formal `T v` with `T = byte` (signed) called from caller
    //    with `T = bit [7:0]` (unsigned) must treat `8'hFF` as signed (-1).
    // 2) Callee return `T` with `T = int` called from caller with `T = real`
    //    must keep the return integral (`3 / 2 == 1.0`, not `1.5`).
    let src = r#"
module top;
  class signed_callee #(type T=bit [7:0]);
    static function int is_neg(T v);
      return (v < 0) ? 1 : 0;
    endfunction
  endclass

  class unsigned_caller #(type T=bit [7:0]);
    static function int check();
      return signed_callee #(byte)::is_neg(8'hFF);
    endfunction
  endclass

  class int_callee #(type T=real);
    static function T get();
      return 3;
    endfunction
  endclass

  class real_caller #(type T=int);
    static function real check();
      return int_callee #(int)::get() / 2;
    endfunction
  endclass

  initial begin
    $display("S|%0d|%0.1f",
      unsigned_caller #(bit [7:0])::check(),
      real_caller #(real)::check());
  end
endmodule
"#;
    assert_eq!(lines(src), vec!["S|1|1.0"]);
}
