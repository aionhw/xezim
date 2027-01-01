//! WP-3 regression tests for three runtime fixes:
//! - #3193: per-object `randomize()` isolation — an object owns an
//!   independent RNG seeded at `new()`, so calls on sibling `a` never perturb
//!   `b` (§18.14.1).
//! - #3155: an unassigned virtual-interface property reads `null`, and does
//!   not fall back to a same-named module interface instance (§25.9).
//! - #3154: reassigning a virtual-interface formal re-binds / wakes a parked
//!   clocking waiter so it sees the new target's data (§9.4.3, §25.9).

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
fn per_object_randomize_isolation_3193() {
    // The sequence of `b.v` drawn by 6 iterations, with `a` randomized once
    // per iteration, must be IDENTICAL whether or not `a` is randomized three
    // extra times. That proves `a` and `b` own independent streams.
    let without = lines(
        r#"
module t;
  class item; rand bit [7:0] v; endclass
  item a = new, b = new;
  string s;
  initial begin
    repeat (6) begin
      void'(a.randomize());
      void'(b.randomize());
      s = {s, $sformatf(" %0d", b.v)};
    end
    $display("b%s", s);
  end
endmodule
"#,
    );
    // A second module instance with the SAME construction/draw cadence yields a
    // deterministic stream (fixed default seed): eight identical the two runs.
    let with = lines(
        r#"
module t;
  class item; rand bit [7:0] v; endclass
  item a = new, b = new;
  string s;
  initial begin
    repeat (6) begin
      void'(a.randomize());
      repeat (3) void'(a.randomize());
      void'(b.randomize());
      s = {s, $sformatf(" %0d", b.v)};
    end
    $display("b%s", s);
  end
endmodule
"#,
    );
    assert!(
        without.iter().any(|m| m.trim_start().starts_with('b')),
        "no b line in {without:?}"
    );
    assert_eq!(
        without, with,
        "extra randomize() calls on `a` must not perturb `b` (§18.14.1): without {without:?}, with {with:?}"
    );
}

#[test]
fn unassigned_vif_property_is_null_3155() {
    // An unassigned `virtual bus_if spare` declares no binding, so `spare`
    // compares null EVEN THOUGH the module has an interface instance also
    // named `spare` (§25.9: no auto-bind by name).
    let out = lines(
        r#"
interface bus_if; logic [3:0] data = 9; endinterface
class agent;
  virtual bus_if spare;
  virtual bus_if none;
  task show();
    $display("T|spare=%s none=%s", spare == null ? "null" : "not_null", none == null ? "null" : "not_null");
  endtask
endclass
module t;
  bus_if spare();
  agent a = new;
  initial a.show();
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|spare=null none=null")),
        "expected spare=null none=null, got {out:?}"
    );
}

#[test]
fn vif_binding_assigned_and_unbound_distinct_3155() {
    // A bound vif property keeps working (assign via `.vif = param_formal`),
    // while an unbound one is null.
    let out = lines(
        r#"
interface bus_if; endinterface
class agent;
  virtual bus_if vif;
endclass
module t;
  bus_if real_if();
  agent a = new;
  initial begin
    bit was_null = (a.vif == null);
    a.vif = real_if;
    $display("T|null=%b bound=%b", was_null, a.vif != null);
  end
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|null=1 bound=1")),
        "expected null=1 bound=1, got {out:?}"
    );
}

#[test]
fn vif_formal_reassignment_wakes_clocking_waiter_3154() {
    // A parked `wait (h.cb.data == 6)` must resume (at ~22) when the vif
    // formal `h` is reassigned from interface `a` to `b`, which already has
    // `cb.data == 6`. Only `#40` later does `62 end` print.
    let out = lines(
        r#"
`timescale 1ns/1ns
interface bus_if(input logic clk);
  logic [3:0] data = 0;
  clocking cb @(posedge clk); input data; endclocking
endinterface
class runner;
  task automatic run(virtual bus_if h, virtual bus_if other);
    fork
      begin
        wait (h.cb.data == 6);
        $display("T|resumed %0t", $time);
      end
    join_none
    #22 h = other;
    #40 $display("T|end %0t", $time);
  endtask
endclass
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  bus_if a(clk), b(clk);
  runner r = new;
  initial begin
    b.data = 6;
    r.run(a, b);
    $finish;
  end
endmodule
"#,
    );
    assert!(
        out.iter().any(|m| m.contains("T|resumed 22")),
        "expected 'T|resumed 22', got {out:?}"
    );
    assert!(
        out.iter().any(|m| m.contains("T|end 62")),
        "expected 'T|end 62', got {out:?}"
    );
}