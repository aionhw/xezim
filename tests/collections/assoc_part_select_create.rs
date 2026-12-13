//! IEEE 1800-2017 §7.8.6, §7.4.1, §8.4, §10.4: a part-select write to an
//! ABSENT associative-array element creates it holding the element type's
//! default — x for a 4-state element, 0 for a 2-state one — with only the
//! selected bits taken from the right-hand side.
//!
//! Four shapes were broken:
//! - an element declared through a typedef of a packed aggregate
//!   (`typedef es_t em_t [int];`) was recorded as a class-handle collection,
//!   so the created element took the null-handle 0 and the whole element read
//!   back 0-filled, losing the 4-state default;
//! - a collection local sharing a class property's name was not seen by the
//!   hiding check, so `other[k][l:r] = v` in a method matched no write arm and
//!   the write was dropped;
//! - selects past the key (`pretzel[1][1][3:2]`, element
//!   `bit [2:0][3:0][7:0]`) and a non-zero-based element range
//!   (`typedef bit [7:4] noodle_t;`) never reached the element's declared
//!   dimensions, so the labels were not normalized and the write was dropped
//!   or landed on the wrong bits;
//! - a NONBLOCKING part-select write (`bagel[32][15:8] <= 8'h11`) to a
//!   subroutine-local associative array committed after the declaring frame
//!   was gone, so the renamed storage was unresolvable and the write was lost.
//! Expected values are from the reference simulator.

use xezim::simulate;

fn messages(src: &str) -> Vec<String> {
    let sim = simulate(src, 1_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

fn assert_line(msgs: &[String], want: &str) {
    assert!(
        msgs.iter().any(|m| m == want),
        "missing {want:?} in {msgs:?}"
    );
}

const PKG: &str = "
  typedef struct packed { logic [7:0] a; logic [7:0] b; logic [15:0] c; } es_t;
  typedef es_t em_t [int];
  typedef bit [31:0] eb_t;
  typedef eb_t emb_t [int];
";

#[test]
fn part_select_create_fills_x_for_a_4state_typedef_element() {
    let msgs = messages(&format!(
        "module t;{PKG}
  em_t m;
  emb_t m2;
  initial begin
    m[1][15:8] = 8'h11;
    m2[1][15:8] = 8'h11;
    #1 $display(\"four=%h two=%h\", m[1], m2[1]);
  end
endmodule"
    ));
    // §7.8.6: the unselected bits of the 4-state element are x; the 2-state
    // (`bit`) element keeps 0.
    assert_line(&msgs, "four=xxxx11xx two=00001100");
}

#[test]
fn part_select_create_fills_x_in_a_subroutine_local() {
    let msgs = messages(&format!(
        "class C;{PKG}
  function em_t hide();
    em_t other;
    other[1][15:8] = 8'h11;
    return other;
  endfunction
endclass
module t;
  C c;
  em_t m;
  initial begin
    c = new;
    m = c.hide();
    #1 $display(\"local=%h exists=%0d\", m[1], m.exists(1));
  end
endmodule"
    ));
    assert_line(&msgs, "local=xxxx11xx exists=1");
}

#[test]
fn same_named_collection_local_hides_the_class_property() {
    let msgs = messages(&format!(
        "class C;{PKG}
  em_t same;
  function em_t hide();
    em_t same;
    same[1][15:8] = 8'h11;
    return same;
  endfunction
endclass
module t;
  C c;
  em_t m;
  em_t same;
  initial begin
    c = new;
    m = c.hide();
    #1 $display(\"local=%h prop=%0d\", m[1], c.same.size());
  end
endmodule"
    ));
    // §8.4: the local hides the same-named property; the write belongs to it.
    assert_line(&msgs, "local=xxxx11xx prop=0");
}

#[test]
fn selects_past_the_key_fold_into_the_packed_element() {
    let msgs = messages(
        "module t;
  typedef bit [2:0][3:0][7:0] pretzel_t;
  typedef logic [2:0][3:0][7:0] logic_pretzel_t;
  typedef pretzel_t pretzel_map_t [int];
  typedef logic_pretzel_t logic_pretzel_map_t [int];
  pretzel_map_t m;
  logic_pretzel_map_t lm;
  initial begin
    m[1][1][3:2] = 16'h1122;
    lm[1][1][3:2] = 16'h1122;
    #1 $display(\"two=%h four=%h\", m[1], lm[1]);
  end
endmodule",
    );
    // §7.4.1: `[1]` selects the middle 32-bit element, `[3:2]` its top two
    // bytes — bits 48..63 of the 96-bit element.
    assert_line(&msgs, "two=000000001122000000000000 four=xxxxxxxx1122xxxxxxxxxxxx");
}

#[test]
fn labels_normalize_against_a_non_zero_based_element_range() {
    let msgs = messages(
        "module t;
  typedef bit [7:4] noodle_t;
  typedef noodle_t noodle_map_t [int];
  class LlamaLodge;
    function noodle_map_t conjure();
      noodle_map_t stash;
      stash[7][7:6] = 2'b10;
      stash[8][5:4] = 2'b01;
      stash[9][4 +: 2] = 2'b10;
      return stash;
    endfunction
  endclass
  LlamaLodge taco;
  noodle_map_t nm;
  initial begin
    taco = new;
    nm = taco.conjure();
    #1 $display(\"n7=%b n8=%b n9=%b\", nm[7], nm[8], nm[9]);
  end
endmodule",
    );
    // The element is declared `bit [7:4]`, so label 7 is physical bit 3.
    assert_line(&msgs, "n7=1000 n8=0001 n9=0010");
}

#[test]
fn nonblocking_part_select_creates_the_local_element() {
    let msgs = messages(
        "module t;
  typedef bit [31:0] biscuit_map_t [int];
  class C;
    task automatic hide(output biscuit_map_t o);
      biscuit_map_t bagel;
      bagel[1][7:0] = 8'h11;
      bagel[32][15:8] <= 8'h11;
      bagel[33][7:0] += 8'h01;
      bagel[34][7:0]++;
      #1;
      o = bagel;
    endtask
  endclass
  C c;
  biscuit_map_t m;
  initial begin
    c = new;
    c.hide(m);
    #1 $display(\"size=%0d k1=%h k32=%h k33=%h k34=%h\",
                m.size(), m[1], m[32], m[33], m[34]);
  end
endmodule",
    );
    // §10.4: the nonblocking write matures in the NBA region, after the
    // declaring frame is off the stack, and still finds its own table.
    assert_line(&msgs, "size=4 k1=00000011 k32=00001100 k33=00000001 k34=00000001");
}

/// #1956, §7.4.6: an index past the key outside its own dimension makes the
/// write do nothing; it does not land on a neighbouring element's bits.
#[test]
fn out_of_range_index_past_the_key_writes_nothing() {
    let msgs = messages(
        "module t;
  bit [1:0][3:0][7:0] m [int];
  int k = -1;
  initial begin
    m[0] = 0;
    m[0][1][k][7:0] = 8'hff;
    m[0][2][0][7:0] = 8'hee;
    #1 $display(\"m0=%h\", m[0]);
  end
endmodule",
    );
    assert_line(&msgs, "m0=0000000000000000");
}
