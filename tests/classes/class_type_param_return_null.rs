//! §8.4 / §8.25 / §13.4.1: a method whose return type is a CLASS TYPE
//! PARAMETER (`function T get();`) returns a handle of the class bound in the
//! receiver's specialization, so a path that falls off the end without a
//! `return` yields `null` (a handle's default), not `x`. This is the
//! specialization-bound twin of the concrete-class `implicit_return_null`
//! fix: `T` bound to a class must seed the implicit return variable null,
//! while `T` bound to an integral type keeps its integral default.

use xezim::simulate;

fn passes(src: &str) {
    let sim = simulate(src, 1000).expect("simulate failed");
    assert!(
        sim.output.iter().any(|o| o.message == "T|PASS"),
        "{:?}",
        sim.output
    );
}

/// A class type parameter bound to a class: falls off the end -> null handle.
#[test]
fn class_type_param_bound_to_class_returns_null_on_missing() {
    passes(
        r#"
class item; int v; endclass
class box #(type T = item);
  function automatic T find(int key);
    if (key == 1) begin
      T r = new;
      r.v = 9;
      return r;
    end
  endfunction
endclass
module top;
  box #(item) b;
  item it;
  initial begin
    b = new;
    it = b.find(1);
    if (it == null || it.v != 9) $fatal(1, "find(1): it.v = %0d", (it == null) ? -1 : it.v);
    it = b.find(0);
    if ((it == null) !== 1'b1) $fatal(1, "find(0): (it == null) = %b, expected 1", (it == null));
    if ((it != null) !== 1'b0) $fatal(1, "find(0): (it != null) = %b, expected 0", (it != null));
    $display("T|PASS");
  end
endmodule
"#,
    );
}

/// The same class type parameter bound to an INTEGRAL type: an integral return
/// must NOT be coerced to a null handle; it keeps its integral default.
#[test]
fn class_type_param_bound_to_integral_keeps_integral_default() {
    passes(
        r#"
class box #(type T = int);
  function automatic T val(int key);
    if (key == 1) return T'(7);
  endfunction
endclass
module top;
  box #(int) b;
  int iv;
  initial begin
    b = new;
    iv = b.val(1);
    if (iv !== 7) $fatal(1, "val(1) = %0d, expected 7", iv);
    iv = b.val(0);
    if (iv !== 0) $fatal(1, "val(0) = %0d, expected 0 (int default)", iv);
    $display("T|PASS");
  end
endmodule
"#,
    );
}

/// A derived class inheriting the type parameter, with `T` bound by the
/// derived-specialization receiver, also yields null on the missing path.
#[test]
fn inherited_type_param_bound_to_class_returns_null() {
    passes(
        r#"
class item; endclass
class base #(type T = item);
  function automatic T pick(int key);
    if (key) begin T r = new; return r; end
  endfunction
endclass
class derived #(type T = item) extends base #(T); endclass
module top;
  derived #(item) d;
  item it;
  initial begin
    d = new;
    it = d.pick(1);
    if (it == null) $fatal(1, "pick(1) must return a handle");
    it = d.pick(0);
    if ((it == null) !== 1'b1) $fatal(1, "pick(0): (it == null) = %b", (it == null));
    $display("T|PASS");
  end
endmodule
"#,
    );
}