//! §20.7, §23.9: array queries (`$size`, `$left`, `$right`, `$high`, `$low`,
//! `$increment`, `$dimensions`, `$unpacked_dimensions`) on a subroutine formal
//! or local that shadows a same-named module variable (vector, scalar, 2D
//! packed, unpacked array, real, or string) must resolve against the active
//! subroutine frame rather than the outer module declaration.

use xezim::simulate;

#[test]
fn array_queries_on_shadowed_subroutine_formals_and_locals() {
    const SRC: &str = r#"
module top;
  typedef logic [0:2][5:2] row_t;

  // Outer module declarations to be shadowed by subroutine formals/locals
  logic [3:0] n = 4'h0;
  logic s = 1'b0;
  logic [1:0][3:0] p2 = 8'h00;
  logic [3:0] ua [5];
  real r = 1.5;
  string st = "abcd";
  logic [3:0] y = 4'h0;
  logic [3:0] lp2 = 4'h0;

  int fails = 0;
  int pass_count = 0;

  task automatic check(input bit ok, input string label);
    if (ok) pass_count++;
    else begin
      $display("FAIL %s", label);
      fails++;
    end
  endtask

  function automatic int popcount_shadow(input logic [7:0] n);
    int cnt;
    cnt = 0;
    for (int i = 0; i < $size(n); i++) cnt += n[i];
    return cnt;
  endfunction

  function automatic int outer_module_n_size();
    return $size(n);
  endfunction

  task automatic check_shadow_all(
    input logic [7:0] n,
    input logic [7:0] s,
    input logic [7:0] p2,
    input logic [7:0] ua,
    input logic [7:0] r,
    input logic [7:0] st
  );
    logic [5:0] y;
    logic [1:0][5:0] lp2;
    logic [0:7] asc;
    logic [15:8] off;
    row_t m;
    y = 6'd0;
    lp2 = '0;
    asc = 8'd0;
    off = 8'd0;
    m = '0;

    // Shadowing module logic [3:0] n
    check($size(n) == 8, "formal_shadows_vec_size");
    check($left(n) == 7, "formal_shadows_vec_left");
    check($right(n) == 0, "formal_shadows_vec_right");
    check($high(n) == 7, "formal_shadows_vec_high");
    check($low(n) == 0, "formal_shadows_vec_low");
    check($increment(n) == 1, "formal_shadows_vec_inc");
    check($dimensions(n) == 1, "formal_shadows_vec_dims");
    check($unpacked_dimensions(n) == 0, "formal_shadows_vec_udims");
    check($size(n, 2) === 32'bx, "formal_out_of_range_dim_is_x");

    // Local logic [5:0] y shadowing module logic [3:0] y
    check($size(y) == 6, "local_shadows_vec_size");
    check($high(y) == 5, "local_shadows_vec_high");
    check($left(y) == 5, "local_shadows_vec_left");

    // Local 2D packed logic [1:0][5:0] lp2 shadowing module logic [3:0] lp2
    check($size(lp2, 1) == 2 && $size(lp2, 2) == 6, "local_2d_packed_shadows_vec");
    check($dimensions(lp2) == 2, "local_2d_packed_dims");
    check($left(asc) == 0 && $right(asc) == 7 && $increment(asc) == -1, "local_ascending_bounds");
    check($low(off) == 8 && $high(off) == 15 && $size(off) == 8, "local_offset_bounds");

    // Shadowing scalar, 2D packed, unpacked array, real, and string module vars
    check($size(s) == 8 && $dimensions(s) == 1, "formal_shadows_scalar");
    check($size(p2) == 8 && $dimensions(p2) == 1, "formal_shadows_2d_packed");
    check($size(ua) == 8 && $dimensions(ua) == 1 && $unpacked_dimensions(ua) == 0, "formal_shadows_unpacked");
    check($size(r) == 8 && $dimensions(r) == 1, "formal_shadows_real");
    check($size(st) == 8 && $dimensions(st) == 1, "formal_shadows_string");

    // Nested begin..end block with its own local still sees enclosing formal n
    begin : inner_blk
      logic [9:0] blk_only;
      blk_only = 10'd0;
      check($size(n) == 8, "nested_block_sees_enclosing_formal");
      check($size(blk_only) == 10, "nested_block_own_local");
    end

    // Typedef local preserves declared bounds and dimensions
    check($size(m, 1) == 3 && $size(m, 2) == 4, "local_typedef_sizes");
    check($left(m, 1) == 0 && $right(m, 1) == 2, "local_typedef_bounds1");
    check($dimensions(m) == 2, "local_typedef_dims");

    // Callee must NOT capture caller's local `n`
    check(outer_module_n_size() == 4, "callee_sees_module_not_caller_local");
  endtask

  task automatic check_string_real_and_queue_shadowing();
    string p2;
    real lp2;
    int n[$];
    p2 = "hello";
    lp2 = 2.5;
    n = '{10, 20, 30};
    check($size(p2) == 5 && $dimensions(p2) == 1, "string_local_shadows_2d_packed");
    check($size(lp2) === 32'bx && $dimensions(lp2) == 0, "real_local_shadows_vec");
    check($size(n) == 3, "local_queue_shadows_module_vec");
  endtask

  initial begin
    check(popcount_shadow(8'hff) == 8, "popcount_shadow_8");
    check($size(n) == 4, "module_unshadowed_n_still_4");
    check_shadow_all(8'hff, 8'h1, 8'h2, 8'h3, 8'h4, 8'h5);
    check_string_real_and_queue_shadowing();
    // Module metadata must be intact after shadowing calls return
    check($dimensions(p2) == 2 && $size(p2, 1) == 2 && $size(p2, 2) == 4, "module_p2_preserved_after_return");
    check($dimensions(lp2) == 1 && $size(lp2) == 4, "module_lp2_preserved_after_return");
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
    assert_eq!(passes, 34, "expected all 34 checks to run");
}
