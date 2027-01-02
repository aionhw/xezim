//! §7.4.1, §20.7: array queries (`$size`, `$left`, `$right`, `$high`, `$low`,
//! `$increment`, `$dimensions`, `$unpacked_dimensions`) on a packed member of
//! an indexed packed-struct array must return the member's declared packed
//! dimensions rather than its flattened bit width.

use xezim::simulate;

#[test]
fn array_queries_on_indexed_packed_struct_members_use_declared_dims() {
    const SRC: &str = r#"
module top;
  typedef struct packed {
    logic [1:0] lvl;
    logic [3:0][3:0] tap;
  } ch_t;

  typedef struct packed {
    logic [1:0] lvl;
    logic [0:2][5:2] tap;
  } asym_t;

  typedef struct packed {
    logic flag;
    asym_t inner;
  } outer_t;

  typedef struct {
    logic en;
    logic [1:0][3:0] code;
    asym_t sub;
  } unpacked_t;

  ch_t ch [2];
  asym_t au [2];
  asym_t [1:0] ap;
  asym_t a2 [2][2];
  outer_t ou [2];
  unpacked_t up [2];
  wire [7:0] q_wire = $size(ch[1].tap);
  int idx = 1;
  int fails = 0;
  int pass_count = 0;

  task automatic check(input bit ok, input string label);
    if (ok) pass_count++;
    else begin
      $display("FAIL %s", label);
      fails++;
    end
  endtask

  initial begin
    // Unpacked array of packed structs with [3:0][3:0] member
    check($size(ch[1].tap) == 4, "ch_tap_size1");
    check($size(ch[1].tap, 2) == 4, "ch_tap_size2");
    check($dimensions(ch[1].tap) == 2, "ch_tap_dims");
    check($unpacked_dimensions(ch[1].tap) == 0, "ch_tap_udims");
    check($bits(ch[1].tap) == 16, "ch_tap_bits");
    check($size(ch[1].lvl) == 2, "ch_lvl_size");

    // Asymmetric bounds [0:2][5:2] on unpacked array, dynamic index
    check($size(au[idx].tap, 1) == 3, "au_size1");
    check($size(au[idx].tap, 2) == 4, "au_size2");
    check($left(au[1].tap, 1) == 0, "au_left1");
    check($right(au[1].tap, 1) == 2, "au_right1");
    check($high(au[1].tap, 1) == 2, "au_high1");
    check($low(au[1].tap, 1) == 0, "au_low1");
    check($increment(au[1].tap, 1) == -1, "au_inc1");
    check($left(au[1].tap, 2) == 5, "au_left2");
    check($right(au[1].tap, 2) == 2, "au_right2");
    check($increment(au[1].tap, 2) == 1, "au_inc2");
    check($bits(au[1].tap) == 12, "au_bits");

    // Packed array of packed structs
    check($size(ap[1].tap, 1) == 3, "ap_size1");
    check($size(ap[1].tap, 2) == 4, "ap_size2");
    check($left(ap[1].tap, 1) == 0, "ap_left1");
    check($dimensions(ap[1].tap) == 2, "ap_dims");

    // 2D unpacked array of packed structs
    check($size(a2[0][1].tap, 1) == 3, "a2_size1");
    check($size(a2[0][1].tap, 2) == 4, "a2_size2");

    // Nested packed struct member
    check($size(ou[1].inner.tap, 1) == 3, "ou_nested_size1");
    check($size(ou[1].inner.tap, 2) == 4, "ou_nested_size2");

    // Indexing into the packed member itself peels one packed dimension
    check($size(au[1].tap[0]) == 4, "au_tap_elem_size");
    check($left(au[1].tap[0]) == 5, "au_tap_elem_left");
    check($right(au[1].tap[0]) == 2, "au_tap_elem_right");

    // Continuous wire initializer form (matches PR reproducer)
    #1;
    check(q_wire == 8'd4, "wire_init_size");

    // Unpacked struct array with packed member + nested packed struct control
    check($size(up[1].code, 1) == 2 && $size(up[1].code, 2) == 4, "unpacked_packed_member");
    check($size(up[1].sub.tap, 1) == 3 && $size(up[1].sub.tap, 2) == 4, "unpacked_nested_packed");

    $finish;
  end
endmodule
"#;

    let sim = simulate(SRC, 100).expect("simulate failed");
    let fails = sim
        .get_signal("fails")
        .and_then(|v| v.to_u64())
        .expect("fails missing");
    let passes = sim
        .get_signal("pass_count")
        .and_then(|v| v.to_u64())
        .expect("pass_count missing");
    assert_eq!(fails, 0, "unexpected failures");
    assert_eq!(passes, 31, "expected all 31 checks to run");
}
