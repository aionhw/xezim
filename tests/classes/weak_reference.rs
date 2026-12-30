//! IEEE 1800-2023 §8.30 (`std::weak_reference#(T)`):
//! - §8.30.1: `T` must be a class type; non-class `T` is a compile-time error.
//! - §8.30.2: `new(referent)` creates a distinct weak_reference instance each time.
//! - §8.30.3: `get()` returns the referent if not yet cleared, else `null`;
//!   `wait (wr.get() == null);` wakes when cleared.
//! - §8.30.4: `clear()` atomically clears the referent to `null`.
//! - §8.30.5: `static function longint get_id(T obj)` returns 0 for `null` and a
//!   unique, deterministic nonzero `longint` per live object, consistent across
//!   derived/base `weak_reference` specializations.

use xezim::simulate;

fn sim_ok(src: &str, max_time: u64) -> String {
    let sim = simulate(src, max_time).unwrap_or_else(|e| panic!("simulation failed:\n{e}"));
    sim.output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn sim_err(src: &str) -> String {
    match simulate(src, 10) {
        Ok(_) => panic!("expected compile-time error, but simulation succeeded:\n{src}"),
        Err(e) => e,
    }
}

#[test]
fn weak_reference_runtime_semantics() {
    const SRC: &str = r#"
class Base;
  int id;
  function new(int id = 0);
    this.id = id;
  endfunction
endclass

class Derived extends Base;
  int extra;
  function new(int id = 0, int extra = 0);
    super.new(id);
    this.extra = extra;
  endfunction
endclass

typedef weak_reference#(Base) wr_base_t;

class Holder;
  weak_reference#(Base) wr_prop;
  function new(Base b);
    wr_prop = new(b);
  endfunction
  function Base fetch();
    return wr_prop.get();
  endfunction
  function void drop();
    wr_prop.clear();
  endfunction
  function longint prop_id(Base b);
    return wr_prop.get_id(b);
  endfunction
  static function longint static_id(Base b);
    return std::weak_reference#(Base)::get_id(b);
  endfunction
endclass

module tb;
  int failures = 0;
  bit waiter_woke = 0;
  bit same_tick_woke = 0;

  initial begin
    Base b1 = new(10);
    Derived d1 = new(20, 99);
    Base b_alias = d1;

    // §8.30.2: Uninitialized weak_reference is null; new(null) is non-null with null referent.
    weak_reference#(Base) wr_uninit;
    weak_reference#(Base) wr_null_ref = new(null);
    weak_reference#(Base) wr1 = new(b1);
    weak_reference#(Base) wr2 = new(b1);
    std::weak_reference#(Derived) wr_d = new(d1);
    wr_base_t wr_td = new(b_alias);
    weak_reference#(Base) wr_arr[2];
    Holder h = new(b1);

    longint id_b1_a, id_b1_b, id_d1_der, id_d1_base, id_d1_std, id_d1_inst, id_d1_null_inst;
    longint id_null_1, id_null_2, id_null_3;

    if (wr_uninit != null) begin
      $display("FAIL: uninitialized weak_reference not null");
      failures++;
    end
    if (wr_null_ref == null) begin
      $display("FAIL: new(null) returned null handle");
      failures++;
    end
    if (wr_null_ref.get() != null) begin
      $display("FAIL: wr_null_ref.get() != null");
      failures++;
    end

    // §8.30.2: Two new(o) calls produce distinct instances with equal get().
    if (wr1 == null || wr2 == null || wr1 == wr2) begin
      $display("FAIL: wr1 and wr2 must be distinct non-null instances");
      failures++;
    end
    if (wr1.get() != b1 || wr2.get() != b1 || wr1.get() != wr2.get()) begin
      $display("FAIL: wr1.get() / wr2.get() mismatch");
      failures++;
    end
    if (wr1.get().id != 10) begin
      $display("FAIL: wr1.get().id = %0d", wr1.get().id);
      failures++;
    end
    if (wr_d.get() != d1 || wr_d.get().extra != 99) begin
      $display("FAIL: wr_d.get() mismatch");
      failures++;
    end
    if (wr_td.get() != b_alias) begin
      $display("FAIL: wr_td.get() mismatch");
      failures++;
    end
    if (h.fetch() != b1) begin
      $display("FAIL: Holder.fetch() mismatch");
      failures++;
    end

    wr_arr[0] = new(b1);
    wr_arr[1] = new(d1);
    if (wr_arr[0].get() != b1 || wr_arr[1].get() != d1) begin
      $display("FAIL: wr_arr get() mismatch");
      failures++;
    end

    // §8.30.5: get_id returns 0 for null (including via null weak_reference handle).
    id_null_1 = weak_reference#(Base)::get_id(null);
    id_null_2 = std::weak_reference#(Derived)::get_id(null);
    id_null_3 = wr_uninit.get_id(null);
    if (id_null_1 != 0 || id_null_2 != 0 || id_null_3 != 0) begin
      $display("FAIL: get_id(null) nonzero: %0d %0d %0d", id_null_1, id_null_2, id_null_3);
      failures++;
    end

    // §8.30.5: Unique, deterministic nonzero id per object, consistent across specializations.
    id_b1_a = weak_reference#(Base)::get_id(b1);
    id_b1_b = h.prop_id(b1);
    if (id_b1_a == 0 || id_b1_a != id_b1_b || id_b1_a != Holder::static_id(b1)) begin
      $display("FAIL: b1 id inconsistent: %0d %0d", id_b1_a, id_b1_b);
      failures++;
    end

    id_d1_der = weak_reference#(Derived)::get_id(d1);
    id_d1_base = weak_reference#(Base)::get_id(b_alias);
    id_d1_std = std::weak_reference#(Base)::get_id(d1);
    id_d1_inst = wr_d.get_id(d1);
    id_d1_null_inst = wr_uninit.get_id(d1);
    if (id_d1_der == 0 || id_d1_der == id_b1_a) begin
      $display("FAIL: d1 id invalid or collides with b1: d1=%0d b1=%0d", id_d1_der, id_b1_a);
      failures++;
    end
    if (id_d1_der != id_d1_base || id_d1_der != id_d1_std || id_d1_der != id_d1_inst || id_d1_der != id_d1_null_inst) begin
      $display("FAIL: d1 id mismatch across specializations: %0d %0d %0d %0d %0d",
               id_d1_der, id_d1_base, id_d1_std, id_d1_inst, id_d1_null_inst);
      failures++;
    end

    // §8.30.4: clear() nulls only that weak_reference instance.
    wr1.clear();
    if (wr1.get() != null) begin
      $display("FAIL: wr1.get() not null after clear()");
      failures++;
    end
    // Idempotent second clear().
    wr1.clear();
    if (wr1.get() != null) begin
      $display("FAIL: wr1.get() not null after second clear()");
      failures++;
    end
    // Other weak_references to b1 remain intact.
    if (wr2.get() != b1 || h.fetch() != b1) begin
      $display("FAIL: wr2 or h cleared unexpectedly");
      failures++;
    end
    // get_id(b1) remains stable after wr1.clear().
    if (weak_reference#(Base)::get_id(b1) != id_b1_a) begin
      $display("FAIL: get_id(b1) changed after wr1.clear()");
      failures++;
    end

    // §8.30.3 + §8.30.4: wait (wr.get() == null) wakes when clear() is called across time.
    fork
      begin
        wait (wr2.get() == null);
        waiter_woke = 1;
      end
      begin
        #10;
        if (waiter_woke != 0) begin
          $display("FAIL: waiter woke before clear()");
          failures++;
        end
        wr2.clear();
      end
    join
    if (waiter_woke != 1 || wr2.get() != null) begin
      $display("FAIL: waiter did not wake on clear() (woke=%0d)", waiter_woke);
      failures++;
    end

    // Same-tick clear() wakeup via #0 / fork-join.
    fork
      begin
        wait (h.wr_prop.get() == null);
        same_tick_woke = 1;
      end
      begin
        #0;
        h.drop();
      end
    join
    if (same_tick_woke != 1 || h.fetch() != null) begin
      $display("FAIL: same-tick waiter did not wake on clear()");
      failures++;
    end

    $display("PASS ids=(%0d,%0d) failures=%0d", id_b1_a, id_d1_der, failures);
  end
endmodule
"#;

    let out1 = sim_ok(SRC, 100);
    let out2 = sim_ok(SRC, 100);
    assert_eq!(out1, out2, "simulation output must be deterministic");
    assert!(
        out1.contains("PASS ids=(1,2) failures=0"),
        "unexpected output:\n{out1}"
    );
}

#[test]
fn weak_reference_nonclass_type_errors() {
    let cases = [
        ("int", "module tb; weak_reference#(int) wr; endmodule"),
        ("logic", "module tb; weak_reference#(logic [7:0]) wr; endmodule"),
        ("string", "module tb; std::weak_reference#(string) wr; endmodule"),
        ("real", "module tb; weak_reference#(real) wr; endmodule"),
        (
            "struct",
            "typedef struct { int x; } s_t; module tb; weak_reference#(s_t) wr; endmodule",
        ),
        (
            "enum",
            "typedef enum { A, B } e_t; module tb; weak_reference#(e_t) wr; endmodule",
        ),
        (
            "typedef_int",
            "typedef int my_i; module tb; weak_reference#(my_i) wr; endmodule",
        ),
        (
            "virtual_if",
            "interface my_if; endinterface module tb; weak_reference#(virtual my_if) wr; endmodule",
        ),
        ("no_param", "module tb; weak_reference wr; endmodule"),
        (
            "static_nonclass",
            "module tb; initial $display(\"%0d\", weak_reference#(int)::get_id(0)); endmodule",
        ),
    ];

    for (label, src) in cases {
        let err = sim_err(src);
        assert!(
            err.contains("weak_reference"),
            "case '{label}' failed with unexpected error: {err}"
        );
    }
}

#[test]
fn weak_reference_invalid_member_error() {
    const SRC: &str = r#"
class Foo;
endclass
module tb;
  initial begin
    Foo f = new;
    weak_reference#(Foo) wr = new(f);
    wr.nonexistent();
  end
endmodule
"#;
    let err = sim_err(SRC);
    assert!(
        err.contains("nonexistent"),
        "expected missing member error, got: {err}"
    );
}

/// §8.30.4/§8.30.5: the builtin `weak_reference` methods have a FIXED
/// signature. `clear()` is a void function with no arguments; `int x =
/// wr.clear();` has no value to use. `clear(1)` passes too many arguments.
#[test]
fn weak_reference_clear_arity_and_void() {
    const SRC: &str = r#"
class Foo;
endclass
module tb;
  initial begin
    Foo f = new;
    int x;
    weak_reference#(Foo) wr = new(f);
    wr.clear(1);
    x = wr.clear();
    $display("done x=%0d", x);
  end
endmodule
"#;
    let err = sim_err(SRC);
    assert!(
        err.contains("too many arguments to 'clear'"),
        "expected arity error for 'clear(1)', got: {err}"
    );
    assert!(
        err.contains("void function 'clear' has no value"),
        "expected void-used-as-value error for 'x = wr.clear()', got: {err}"
    );
}

/// §8.30.5: `$typename(weak_reference#(T)::get_id(obj)) == "longint"` and
/// `get_id(.obj(b))` with a named argument resolve to the same value.
#[test]
fn weak_reference_get_id_typename_and_named_arg() {
    const SRC: &str = r#"
class Base; endclass
class Sub extends Base; endclass
module top;
  typedef std::weak_reference#(Base) base_ref;
  typedef std::weak_reference#(Sub)  sub_ref;
  Sub s = new;
  Base b = s;
  initial begin
    $display("tn=%s longint=%0d named_eq=%0d (exp longint 1 1)",
             $typename(base_ref::get_id(b)),
             type(base_ref::get_id(b)) == type(longint),
             base_ref::get_id(.obj(b)) == sub_ref::get_id(s));
  end
endmodule
"#;
    let out = sim_ok(SRC, 10);
    assert!(
        out.contains("tn=longint longint=1 named_eq=1"),
        "expected typename/named-arg output, got: {out}"
    );
}

/// §8.30.1: a package-scoped user class named `weak_reference` is a USER
/// class, not the builtin `std::weak_reference`. Assignment through a module
/// `user_pkg::weak_reference#(Base)` variable must construct the user class
/// (not get hijacked into the builtin container).
#[test]
fn weak_reference_user_class_shadowing() {
    const SRC: &str = r#"
class Base; endclass
class Sub extends Base; int marker; endclass
package user_pkg;
  class weak_reference #(type T = Base);
    int marker;
    static int id = 42;
  endclass
endpackage
module top;
  initial begin
    Sub s = new;
    user_pkg::weak_reference#(Base) shadow = new;
    shadow.marker = 42;
    $display("shadow=%0d", shadow.marker);
  end
endmodule
"#;
    let out = sim_ok(SRC, 10);
    assert!(
        out.contains("shadow=42"),
        "expected user-class weak_reference field, got: {out}"
    );
}
