//! IEEE 1800-2023 §7.12–§7.12.5 array manipulation methods semantics and performance:
//! - Non-zero-based (`[2:5]`) & descending (`[3:0]`) fixed arrays in locators, ordering,
//!   reductions, and `map()` (#20)
//! - Chained locator receivers (`a.find(x) with (...).unique()`, `.sum()`), string `min`/`max`,
//!   4-state (`===`) `unique`/`unique_index`, queue `sort`/`rsort` with struct/sub-array
//!   elements, and multi-D ordering (`reverse`/`shuffle`) (#21)
//! - Empty-array reductions (`product() == 0`, `with`-typed width, real empty reductions),
//!   4-state X/Z propagation in `sum`/`product`/`and`/`or`/`xor`, >128-bit reductions,
//!   signed `with` reductions, and multi-D unparenthesized/nested `with` reductions (#22)
//! - Iterator variable scoping (restoring shadowed locals), struct member named `index`
//!   disambiguation (`item.index` vs `item.index(1)`), `item.index(dim)` argument, and
//!   2nd index iterator argument (`find(it, idx)`, `sum(it, idx)`) (#23)
//! - IEEE 1800-2023 §7.12.5 `map()` across queues, dynamic arrays, fixed arrays, associative
//!   arrays, and type-changing maps (`int` -> `string`) (#24)
//! - Short-circuit evaluation for `find_first`/`find_first_index`/`find_last`/`find_last_index`,
//!   zero-copy `output`/`inout` array writeback across fixed/dynamic/queue arrays, and
//!   single-evaluation slice queries (#10)

use xezim::simulate;

fn sim_lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulation should succeed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

fn assert_has(out: &[String], expected: &str) {
    assert!(
        out.iter().any(|l| l == expected),
        "missing {expected:?} in {out:?}"
    );
}

#[test]
fn non_zero_and_descending_fixed_arrays_across_manip_methods() {
    let out = sim_lines(
        r#"
module top;
  int fa[2:5] = '{10, 20, 30, 40};
  int fd[3:0] = '{10, 20, 30, 40};
  int q_res[$];

  initial begin
    q_res = fa.find_index with (item > 15);
    $display("20a_sum=%0d idx=%p", fa.sum(), q_res);

    q_res = fd.find_first_index with (item > 15);
    $display("20b_first_idx=%p", q_res);
    q_res = fd.find_last_index with (item > 15);
    $display("20b_last_idx=%p", q_res);

    fa.reverse();
    fd.reverse();
    $display("20c_fa=%0d_%0d_%0d_%0d fd=%0d_%0d_%0d_%0d",
             fa[2], fa[3], fa[4], fa[5], fd[3], fd[2], fd[1], fd[0]);

    fa.sort();
    $display("20c_fa_sort=%0d_%0d_%0d_%0d", fa[2], fa[3], fa[4], fa[5]);
    fa.rsort();
    $display("20c_fa_rsort=%0d_%0d_%0d_%0d", fa[2], fa[3], fa[4], fa[5]);
    fa.sort(x) with (-x);
    $display("20c_fa_sortw=%0d_%0d_%0d_%0d", fa[2], fa[3], fa[4], fa[5]);
  end
endmodule
"#,
    );
    assert_has(&out, "20a_sum=100 idx='{3, 4, 5}");
    assert_has(&out, "20b_first_idx='{2}");
    assert_has(&out, "20b_last_idx='{0}");
    assert_has(&out, "20c_fa=40_30_20_10 fd=40_30_20_10");
    assert_has(&out, "20c_fa_sort=10_20_30_40");
    assert_has(&out, "20c_fa_rsort=40_30_20_10");
    assert_has(&out, "20c_fa_sortw=40_30_20_10");
}

#[test]
fn chained_locators_string_min_max_4state_unique_and_multidim_ordering() {
    let out = sim_lines(
        r#"
module top;
  typedef struct { int k; int v; } kv_t;
  int ia[5] = '{3, 7, 2, 7, 9};
  int q_src[$] = '{10, 20, 10};
  int q_res[$];
  string sa[3] = '{"b", "aa", "a9"};
  string sq[$];
  logic [1:0] l4[4] = '{2'b0x, 2'b0z, 2'b00, 2'b0x};
  logic [1:0] l4_q[$];
  kv_t kq[$] = '{'{2, 20}, '{1, 10}, '{3, 30}};
  int m2d[2][2] = '{'{1, 2}, '{3, 4}};

  initial begin
    q_res = ia.find(x) with (x > 5).unique();
    $display("21a_chain_uniq=%0d_%p", q_res.size(), q_res);
    $display("21a_chain_bytesum=%0d", $signed(ia.find(x) with (x > 5).sum() with (byte'(item * 60))));

    q_res = q_src.unique();
    $display("21b_qu=%p src=%p", q_res, q_src);

    sq = sa.min();
    $display("21c_smin=%p", sq);
    sq = sa.max();
    $display("21c_smax=%p", sq);

    l4_q = l4.unique();
    $display("21d_l4_uniq_sz=%0d", l4_q.size());
    q_res = l4.unique_index();
    $display("21d_l4_uidx=%p", q_res);

    kq.rsort(e) with (e.k);
    $display("21e_qsort=%0d_%0d_%0d", kq[0].v, kq[1].v, kq[2].v);

    m2d.reverse();
    $display("21f_m2d=%0d_%0d_%0d_%0d", m2d[0][0], m2d[0][1], m2d[1][0], m2d[1][1]);
  end
endmodule
"#,
    );
    assert_has(&out, "21a_chain_uniq=2_'{7, 9}");
    assert_has(&out, "21a_chain_bytesum=100");
    assert_has(&out, "21b_qu='{10, 20} src='{10, 20, 10}");
    assert_has(&out, "21c_smin='{\"a9\"}");
    assert_has(&out, "21c_smax='{\"b\"}");
    assert_has(&out, "21d_l4_uniq_sz=3");
    assert_has(&out, "21d_l4_uidx='{0, 1, 2}");
    assert_has(&out, "21e_qsort=30_20_10");
    assert_has(&out, "21f_m2d=3_4_1_2");
}

#[test]
fn reductions_empty_4state_wide_signed_and_multidim() {
    let out = sim_lines(
        r#"
module top;
  int empty_q[$];
  real empty_rq[$];
  logic [3:0] la[3] = '{4'b1000, 4'b01x0, 4'b0001};
  bit [255:0] wide_a[2];
  int pos_a[3] = '{200, 200, 109};
  byte unsigned ua[3] = '{8'd200, 8'd100, 8'd15};
  int m2d[2][2] = '{'{5, 10}, '{15, 20}};

  initial begin
    wide_a[0] = 256'd1 << 200;
    wide_a[1] = 256'd1 << 200;
    $display("22a_prod=%0d_%f", empty_q.product(), empty_rq.product());
    $display("22b_bits=%0d", $bits(empty_q.sum() with (16'(item))));
    $display("22c_or=%b sum=%b", la.or(), la.sum());
    $display("22d_wide=%0d", (wide_a.sum()) >> 201);
    $display("22e_s8=%0d", $signed(pos_a.sum() with (8'sd0 + signed'(8'(item)))));
    $display("22f_us=%0d msum=%0d msum_nested=%0d",
             ua.sum(),
             m2d.sum() with (item.sum),
             m2d.sum() with (item.sum() with (item * 2)));
  end
endmodule
"#,
    );
    assert_has(&out, "22a_prod=0_0.000000");
    assert_has(&out, "22b_bits=16");
    assert_has(&out, "22c_or=11x1 sum=xxxx");
    assert_has(&out, "22d_wide=1");
    assert_has(&out, "22e_s8=-3");
    assert_has(&out, "22f_us=59 msum=50 msum_nested=100");
}

#[test]
fn iterator_scoping_struct_index_member_and_second_index_argument() {
    let out = sim_lines(
        r#"
module top;
  typedef struct { int index; int val; } s_idx_t;
  typedef struct packed { logic [7:0] index; logic [7:0] val; } ps_idx_t;
  s_idx_t sia[2] = '{'{100, 1}, '{200, 2}};
  ps_idx_t psia[2] = '{'{8'd100, 8'd1}, '{8'd200, 8'd2}};
  int m2d[2][2] = '{'{1, 2}, '{3, 4}};
  int arr3[3] = '{10, 20, 30};
  int q_res[$];

  function automatic void test_scope();
    int x = 999;
    int item = 777;
    int a[3] = '{10, 20, 30};
    int s1 = a.sum(x) with (x + item);
    int s2 = a.sum() with (item + x);
    $display("23a_x=%0d item=%0d s1=%0d s2=%0d", x, item, s1, s2);
  endfunction

  initial begin
    test_scope();
    $display("23b_sia=%0d sia_i1=%0d",
             sia.sum() with (item.index),
             sia.sum() with (item.index(1)));
    $display("23b_packed=%0d packed_i1=%0d",
             psia.sum() with (item.index),
             psia.sum() with (item.index(1)));
    q_res = psia.find_index with (item.index == 8'd200);
    $display("23b_packed_find=%p", q_res);

    $display("23c_idx1=%0d", m2d.sum(row) with (row.sum(col) with (col + row.index(1) * 10)));

    q_res = arr3.find(it, idx) with (idx >= 1 && it > 15);
    $display("23d_find_iter2=%p", q_res);
    $display("23e_sum_iter2=%0d", arr3.sum(it, idx) with (it + idx * 3 + it.idx));
  end
endmodule
"#,
    );
    assert_has(&out, "23a_x=999 item=777 s1=2391 s2=3057");
    assert_has(&out, "23b_sia=300 sia_i1=1");
    assert_has(&out, "23b_packed=44 packed_i1=1");
    assert_has(&out, "23b_packed_find='{1}");
    assert_has(&out, "23c_idx1=30");
    assert_has(&out, "23d_find_iter2='{20, 30}");
    assert_has(&out, "23e_sum_iter2=72");
}

#[test]
fn array_map_method_across_containers_and_types() {
    let out = sim_lines(
        r#"
module top;
  function automatic void test_map();
    int offset = 5;
    int src[3] = '{1, 2, 3};
    int dst[$];
    int aa_src[string];
    int aa_dst[string];
    int fx_src[2:4] = '{10, 20, 30};
    int fx_dst[2:4];
    string s_dst[$];

    dst = src.map(x, i) with (x + offset + i);
    $display("24a_map_local=%p", dst);

    aa_src["b"] = 2;
    aa_src["a"] = 1;
    aa_dst = aa_src.map(v) with (v * 10);
    $display("24b_map_aa=%0d_%0d", aa_dst["a"], aa_dst["b"]);

    fx_dst = fx_src.map(v, idx) with (v + idx);
    $display("24c_map_fx=%0d_%0d_%0d", fx_dst[2], fx_dst[3], fx_dst[4]);

    s_dst = fx_src.map(v) with ($sformatf("v%0d", v));
    $display("24d_map_str=%s_%s_%s", s_dst[0], s_dst[1], s_dst[2]);
  endfunction

  initial test_map();
endmodule
"#,
    );
    assert_has(&out, "24a_map_local='{6, 8, 10}");
    assert_has(&out, "24b_map_aa=10_20");
    assert_has(&out, "24c_map_fx=12_23_34");
    assert_has(&out, "24d_map_str=v10_v20_v30");
}

#[test]
fn short_circuit_find_first_last_and_array_call_writeback_and_slice_queries() {
    let out = sim_lines(
        r#"
module top;
  int visits = 0;
  function automatic bit pred(int v);
    visits++;
    return v == 20;
  endfunction

  function automatic void bump_q(inout int q[$]);
    for (int i = 0; i < q.size(); i++) q[i] += 100;
    q.push_back(999);
  endfunction

  function automatic void fill_fx(output int d[]);
    d = new[3];
    d[0] = 7;
    d[1] = 8;
    d[2] = 9;
  endfunction

  int a[5] = '{10, 20, 30, 20, 50};
  int q[$] = '{1, 2, 3};
  int fx_out[2:4];
  int slice_idx_evals = 0;

  function automatic int idx_base();
    slice_idx_evals++;
    return 2;
  endfunction

  initial begin
    int r[$];
    visits = 0;
    r = a.find_first with (pred(item));
    $display("SC_FIRST r=%p visits=%0d", r, visits);

    visits = 0;
    r = a.find_first_index with (pred(item));
    $display("SC_FIRST_IDX r=%p visits=%0d", r, visits);

    visits = 0;
    r = a.find_last with (pred(item));
    $display("SC_LAST r=%p visits=%0d", r, visits);

    visits = 0;
    r = a.find_last_index with (pred(item));
    $display("SC_LAST_IDX r=%p visits=%0d", r, visits);

    bump_q(q);
    $display("WB_Q=%p", q);

    fill_fx(fx_out);
    $display("WB_FX=%0d_%0d_%0d", fx_out[2], fx_out[3], fx_out[4]);

    slice_idx_evals = 0;
    $display("SLICE_SZ=%0d evals=%0d", $size(a[idx_base() +: 2]), slice_idx_evals);
  end
endmodule
"#,
    );
    assert_has(&out, "SC_FIRST r='{20} visits=2");
    assert_has(&out, "SC_FIRST_IDX r='{1} visits=2");
    assert_has(&out, "SC_LAST r='{20} visits=2");
    assert_has(&out, "SC_LAST_IDX r='{3} visits=2");
    assert_has(&out, "WB_Q='{101, 102, 103, 999}");
    assert_has(&out, "WB_FX=7_8_9");
    assert_has(&out, "SLICE_SZ=2 evals=1");
}
