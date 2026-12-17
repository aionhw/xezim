//! §8.4 / §13.4.1: a function whose return type is a class handle starts with
//! the type's default value, `null`. A path that falls off the end without a
//! `return` or an assignment to the function name therefore yields `null`, not
//! `x`: `h == null` is 1, and `h != null` is 0. UVM's
//! `uvm_factory::find_wrapper_by_name` does exactly this for an unknown type
//! name, so an `x` handle made `if (w == null)` skip its branch and a `?:` on it
//! evaluate both arms.

use xezim::simulate;

fn passes(src: &str) {
    let sim = simulate(src, 1000).expect("simulate failed");
    assert!(
        sim.output.iter().any(|o| o.message == "T|PASS"),
        "{:?}",
        sim.output
    );
}

/// A free (module-scope) function that returns a handle on one path only.
#[test]
fn free_function_falling_off_the_end_returns_null() {
    passes(
        r#"
class c; int v; endclass
module top;
  function automatic c find(int key);
    c t;
    if (key == 1) begin t = new; return t; end
  endfunction
  c h;
  initial begin
    h = find(1);
    if (h == null) $fatal(1, "find(1) must return a handle");
    h = find(0);
    if ((h == null) !== 1'b1) $fatal(1, "find(0): (h == null) = %b, expected 1", (h == null));
    if ((h != null) !== 1'b0) $fatal(1, "find(0): (h != null) = %b, expected 0", (h != null));
    $display("T|PASS");
  end
endmodule
"#,
    );
}

/// The shape UVM uses: a class METHOD returning a handle, with no final return.
#[test]
fn class_method_falling_off_the_end_returns_null() {
    passes(
        r#"
class item; int v; endclass
class registry;
  item tab [string];
  function item find(string key);
    if (tab.exists(key)) return tab[key];
  endfunction
endclass
module top;
  registry r; item it;
  initial begin
    r = new; it = new; it.v = 7; r.tab["a"] = it;
    it = r.find("a");
    if (it == null || it.v != 7) $fatal(1, "find(a) wrong");
    it = r.find("zz");
    if ((it == null) !== 1'b1) $fatal(1, "find(zz): (it == null) = %b, expected 1", (it == null));
    if ((it != null) !== 1'b0) $fatal(1, "find(zz): (it != null) = %b, expected 0", (it != null));
    $display("T|PASS");
  end
endmodule
"#,
    );
}

/// 500 calls, half of which miss: every miss is null, every hit is intact.
#[test]
fn repeated_calls_keep_null_on_the_missing_path() {
    passes(
        r#"
class c; int v; endclass
module top;
  function automatic c find(int key);
    c t;
    if (key % 2 == 1) begin t = new; t.v = key; return t; end
  endfunction
  int fails = 0, nulls = 0;
  c h;
  initial begin
    for (int k = 0; k < 500; k++) begin
      h = find(k);
      if (k % 2 == 1) begin if (h == null || h.v != k) fails++; end
      else begin if ((h == null) !== 1'b1) fails++; else nulls++; end
    end
    if (fails != 0 || nulls != 250) $fatal(1, "fails=%0d nulls=%0d", fails, nulls);
    $display("T|PASS");
  end
endmodule
"#,
    );
}
