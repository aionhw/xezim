//! §18.5.9 — a constraint may read a member of a rand object array's element
//! picked by a rand variable (`probe == h[pick].x`). The pick and the element
//! are solved together with the rest of the class, so another constraint that
//! needs the joint solver (an index-weighted `sum() with`, §7.12.3) is still
//! met on every call.

use xezim::simulate;

fn u(sim: &xezim::compiler::Simulator, n: &str) -> u64 {
    sim.get_signal(n)
        .or_else(|| sim.get_signal(&format!("tb.{}", n)))
        .unwrap_or_else(|| panic!("signal not found: {}", n))
        .to_u64()
        .unwrap()
}

#[test]
fn element_picked_by_rand_index_joins_the_joint_solve() {
    const SRC: &str = r#"
class Item;
  rand bit [6:0] x;
endclass

class C;
  rand int pick;
  rand Item h[1:3];
  rand bit [6:0] probe;
  rand bit [4:0] w[2:5];
  constraint c_pick  { pick inside {[1:3]}; }
  constraint c_probe { probe == h[pick].x; }
  constraint c_w     { w.sum() with (int'(item) * item.index) == 120; }
  function new();
    foreach (h[i]) h[i] = new();
  endfunction
endclass

module tb;
  int failures = 0;
  bit [3:0] seen = 0;
  initial begin
    C c = new();
    repeat (60) begin
      automatic int s = 0;
      if (c.randomize() != 1) failures++;
      if (c.pick < 1 || c.pick > 3 || c.probe != c.h[c.pick].x) failures++;
      foreach (c.w[i]) s += c.w[i] * i;
      if (s != 120) failures++;
      seen[c.pick] = 1;
    end
    if (seen[3:1] != 3'b111) failures++;
  end
endmodule
"#;
    let sim = simulate(SRC, 400_000).expect("simulate failed");
    assert_eq!(
        u(&sim, "failures"),
        0,
        "§18.5.9: an element picked by a rand index is solved with the class"
    );
}
