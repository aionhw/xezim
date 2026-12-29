//! IEEE 1800 §19.11.1/§19.11.3: type coverage computation.
//!
//! With `type_option.merge_instances`, the type bins are the union of the
//! instances' bins compared by bin name (the §19.11.3 examples), an
//! overlapping bin's count is the sum over its instances, and a bin is
//! covered only at the maximum `at_least` of the instances (§19.11.1).
//! Without it, a coverpoint's type coverage weights each instance by the
//! coverpoint's `option.weight` in that instance. Per-instance coverage
//! under `merge_instances` needs `option.get_inst_coverage` (§19.7).

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.trim().to_string())
        .collect()
}

fn assert_line(lines: &[String], want: &str) {
    assert!(
        lines.iter().any(|l| l == want),
        "expected `{want}`, got {lines:?}"
    );
}

/// The §19.11.3 array-bin example: `b[1]` overlaps, so the type has
/// bins b[0], b[1], b[2] and 2 covered is 66.67. Without
/// `option.get_inst_coverage` an instance reports the type coverage;
/// with it, gv1 is 100 and gv2 is 50, as the example states.
#[test]
fn merged_union_of_array_bins() {
    let l = lines(
        r#"
module top;
  int a;
  covergroup gt(int l, h);
    type_option.merge_instances = 1;
    cp: coverpoint a { bins b[] = {[l:h]}; }
  endgroup
  covergroup gi(int l, h);
    type_option.merge_instances = 1;
    option.get_inst_coverage = 1;
    cp: coverpoint a { bins b[] = {[l:h]}; }
  endgroup
  int c, t;
  initial begin
    gt g1 = new(0, 1), g2 = new(1, 2);
    gi h1 = new(0, 1), h2 = new(1, 2);
    a = 0; g1.sample(); h1.sample();
    a = 1; g1.sample(); g2.sample(); h1.sample(); h2.sample();
    $display("type %0.2f cp %0.2f", gt::get_coverage(), gt::cp::get_coverage());
    void'(gt::get_coverage(c, t)); $display("counts %0d/%0d", c, t);
    $display("inst %0.2f %0.2f", g1.get_inst_coverage(), g2.get_inst_coverage());
    $display("tracked %0.2f %0.2f cp %0.2f %0.2f",
      h1.get_inst_coverage(), h2.get_inst_coverage(),
      h1.cp.get_inst_coverage(), h2.cp.get_inst_coverage());
  end
endmodule
"#,
    );
    assert_line(&l, "type 66.67 cp 66.67");
    assert_line(&l, "counts 2/3");
    assert_line(&l, "inst 66.67 66.67");
    assert_line(&l, "tracked 100.00 50.00 cp 100.00 50.00");
}

/// The §19.11.3 automatic-bin example: `auto[0:3]`.. and `auto[0:7]`..
/// share no name (the ignored value 3 renames nothing and empties no
/// bin), so the type has 64 + 32 = 96 bins.
#[test]
fn merged_union_of_auto_bins() {
    let l = lines(
        r#"
module top;
  bit [7:0] a;
  covergroup ga(int abm);
    type_option.merge_instances = 1;
    option.auto_bin_max = abm;
    cp: coverpoint a { ignore_bins i = {3}; }
  endgroup
  int c, t;
  initial begin
    ga g1 = new(64), g2 = new(32);
    a = 0; g1.sample(); g2.sample();
    void'(ga::get_coverage(c, t));
    $display("counts %0d/%0d", c, t);
  end
endmodule
"#,
    );
    assert_line(&l, "counts 2/96");
}

/// §19.11.1: a merged bin needs the maximum `at_least` of the
/// instances. Two hits of `b` against a maximum of 3 cover nothing;
/// the third hit covers it.
#[test]
fn merged_at_least_is_the_maximum() {
    let l = lines(
        r#"
module top;
  int v;
  covergroup cg(int al);
    type_option.merge_instances = 1;
    cp: coverpoint v { option.at_least = al; bins b = {0}; bins c = {1}; }
  endgroup
  initial begin
    cg c1 = new(1), c2 = new(3);
    v = 0; c1.sample(); c2.sample();
    $display("two %0.2f", cg::get_coverage());
    c1.sample();
    $display("three %0.2f", cg::get_coverage());
  end
endmodule
"#,
    );
    assert_line(&l, "two 0.00");
    assert_line(&l, "three 50.00");
}

/// §19.11.3 without `merge_instances`: a coverpoint's type coverage is
/// weighted by the coverpoint's `option.weight` in each instance —
/// (1*100 + 3*0) / 4 = 25, not the plain mean 50.
#[test]
fn type_item_coverage_is_weighted() {
    let l = lines(
        r#"
module top;
  int v;
  covergroup cg(int w);
    cp: coverpoint v { option.weight = w; bins lo = {0}; bins hi = {1}; }
  endgroup
  initial begin
    cg c1 = new(1), c2 = new(3);
    v = 0; c1.sample();
    v = 1; c1.sample();
    $display("cp %0.2f", cg::cp::get_coverage());
  end
endmodule
"#,
    );
    assert_line(&l, "cp 25.00");
}

/// Merged cross bins union by product name: the axis bins differ per
/// instance, so no product overlaps and the totals add.
#[test]
fn merged_union_of_cross_bins() {
    let l = lines(
        r#"
module top;
  int a, b;
  covergroup gx(int l, h);
    type_option.merge_instances = 1;
    cpa: coverpoint a { bins x[] = {[l:h]}; }
    cpb: coverpoint b { bins y = {0}; }
    cx: cross cpa, cpb;
  endgroup
  int c, t;
  initial begin
    gx g1 = new(0, 1), g2 = new(1, 2);
    a = 0; b = 0; g1.sample();
    a = 1; g1.sample(); g2.sample();
    void'(gx::cx::get_coverage(c, t));
    $display("cross %0d/%0d", c, t);
  end
endmodule
"#,
    );
    // Products <x[0],y>, <x[1],y> (shared), <x[2],y>: 2 of 3 covered.
    assert_line(&l, "cross 2/3");
}
