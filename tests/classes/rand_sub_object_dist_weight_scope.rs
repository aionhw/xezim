//! §18.5.4, §18.5.9: the weights of a rand sub-object's own `dist`
//! (`b dist { 1 :/ pct, 0 :/ 100 - pct }`) are expressions of the
//! sub-object's scope, and those of an enclosing object's `dist` on a
//! sub-object member are expressions of the enclosing scope. When the
//! enclosing class also constrained the child against its own state
//! (`c.cnt inside {[lo:hi]}`), the joint solve read the child's weights in
//! the parent: a parent `pct` decided the child's draw, and with no such
//! name in the parent every randomize() failed. A parent `dist` pushed down
//! into the child's solve read its weights in the child instead.

use xezim::simulate;

const SRC: &str = r#"
class child;
  rand int unsigned cnt;
  rand bit b;
  rand bit [3:0] v;
  int pct = 0;                                  // b must always be 0
  int w = 0;
  constraint dist_c { b dist { 1 :/ pct, 0 :/ 100 - pct }; }
  constraint v_c { v inside {[4:7]}; }
endclass
class parent;                                   // has its own `pct`
  rand child c;
  int unsigned lo = 100, hi = 200;
  int pct = 100;
  constraint cnt_c { c.cnt inside {[lo:hi]}; }
  function new(); c = new(); endfunction
endclass
class no_pct_parent;                            // no `pct` at all
  rand child c;
  int unsigned lo = 10, hi = 20;
  constraint cnt_c { c.cnt inside {[lo:hi]}; }
  function new(); c = new(); endfunction
endclass
class push_parent;                              // parent's weight, child's name
  rand child c;
  int w = 1;
  constraint p_c { c.v dist { 5 := 1, 6 := w }; }
  function new(); c = new(); endfunction
endclass
module top;
  initial begin
    parent p = new();
    no_pct_parent q = new();
    push_parent pp = new();
    int fails = 0, ones = 0, bad_cnt = 0, sixes = 0;
    repeat (40) begin
      if (!p.randomize()) fails++;
      else begin ones += p.c.b; if (!(p.c.cnt inside {[100:200]})) bad_cnt++; end
      if (!q.randomize()) fails++;
      else begin ones += q.c.b; if (!(q.c.cnt inside {[10:20]})) bad_cnt++; end
      if (!pp.randomize()) fails++;
      else if (pp.c.v == 6) sixes++;
    end
    $display("FAILS %0d ONES %0d BAD_CNT %0d", fails, ones, bad_cnt);
    $display("SIXES_SEEN %0d", sixes > 0);
  end
endmodule
"#;

#[test]
fn sub_object_dist_weights_read_in_their_own_scope() {
    let sim = simulate(SRC, 100).expect("simulate failed");
    let msgs: Vec<&str> = sim.output.iter().map(|l| l.message.as_str()).collect();
    assert!(msgs.contains(&"FAILS 0 ONES 0 BAD_CNT 0"), "{msgs:?}");
    assert!(msgs.contains(&"SIXES_SEEN 1"), "{msgs:?}");
}
