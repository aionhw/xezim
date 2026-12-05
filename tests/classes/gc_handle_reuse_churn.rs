//! Class-heap handle reuse (E.6-2): with the free-list active, a swept
//! object's handle is recycled by the next `new()`. This churns many
//! short-lived objects across time advances (which trigger the class-heap
//! sweep) and asserts each freshly-created object sees only its own
//! `new()`-initialized state — never a recycled handle's leftover fields or
//! array contents. Together with the ObjectHeap unit tests, this guards the
//! full-scan + sweep-prune + handle-reuse path end to end.

#[test]
fn churned_objects_reuse_handles_without_state_bleed() {
    let src = r#"
class plaque;
  int tag;
  bit [7:0] data[8];
  rand int rnd;
  constraint c_range { rnd inside {[0:3]}; }
  function new(int t);
    tag = t;
    for (int i=0; i<8; i++) data[i] = i;
    rnd = -1;
  endfunction
  function automatic void check(int expect_tag);
    if (tag != expect_tag) $fatal(1, "stale tag %0d <> %0d", tag, expect_tag);
    for (int i=0; i<8; i++) begin
      if (data[i] != i) $fatal(1, "stale data[%0d]=%0d", i, data[i]);
    end
    if (rnd < 0) $fatal(1, "rnd not randomized");
  endfunction
endclass
module top;
  plaque h;
  int t;
  initial begin
    // Churn roughly CLASS_GC_MIN_ALLOCS-scale object births and deaths across
    // many time advances so the sweep runs repeatedly and handles recycle.
    for (int j=0; j<4096; j++) begin
      t = j;
      h = new(j);
      if (!h.randomize()) $fatal(1, "randomize #%0d", j);
      h.check(j);
      h = null;
      if (j % 16 == 15) #1;
    end
    $display("T|PASS");
    $finish;
  end
endmodule
"#;
    let sim = xezim::simulate(src, 2000).expect("simulate");
    assert!(
        sim.output.iter().any(|o| o.message == "T|PASS"),
        "Expected T|PASS in output, got: {:?}",
        sim.output
    );
}