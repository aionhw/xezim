//! §19.11.1/§19.11.2: a coverpoint or cross whose bins are all ignored
//! has a zero denominator: it does not contribute to the parent
//! covergroup's weighted average, a direct query returns 0.0 for a
//! nonzero weight and 100.0 for weight 0, and the two-argument form
//! assigns zero to both arguments. An automatic bin left with no value
//! by `ignore_bins` likewise does not contribute (§19.11.1 example).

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

#[test]
fn all_ignored_coverpoint_excluded_from_parent() {
    let l = lines(
        r#"
module tb;
  int v, w;
  covergroup cg_w5;
    a: coverpoint v { option.weight = 5; bins b = {0}; ignore_bins ig = {0}; }
    b: coverpoint w { bins lo = {0}; }
  endgroup
  covergroup cg_w0;
    a: coverpoint v { option.weight = 0; bins b = {0}; ignore_bins ig = {0}; }
    b: coverpoint w { bins lo = {0}; }
  endgroup
  cg_w5 c5;
  cg_w0 c0;
  int num, den;
  real r;
  initial begin
    c5 = new;
    c0 = new;
    v = 0; w = 0;
    c5.sample();
    c0.sample();
    // The excluded coverpoint must not drag the parent average down,
    // whatever its weight.
    $display("parent w5 inst=%0.2f type=%0.2f", c5.get_inst_coverage(), c5.get_coverage());
    $display("parent w0 inst=%0.2f", c0.get_inst_coverage());
    // Direct queries: the coverpoint's weight decides 0.0 vs 100.0.
    $display("cp w5 inst=%0.2f type=%0.2f", c5.a.get_inst_coverage(), c5.a.get_coverage());
    $display("cp w0 inst=%0.2f type=%0.2f", c0.a.get_inst_coverage(), c0.a.get_coverage());
    num = 9; den = 9; r = c5.a.get_inst_coverage(num, den);
    $display("cp w5 counts r=%0.2f %0d/%0d", r, num, den);
    num = 9; den = 9; r = c0.a.get_inst_coverage(num, den);
    $display("cp w0 counts r=%0.2f %0d/%0d", r, num, den);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "parent w5 inst=100.00 type=100.00");
    assert_line(&l, "parent w0 inst=100.00");
    assert_line(&l, "cp w5 inst=0.00 type=0.00");
    assert_line(&l, "cp w0 inst=100.00 type=100.00");
    assert_line(&l, "cp w5 counts r=0.00 0/0");
    assert_line(&l, "cp w0 counts r=100.00 0/0");
}

#[test]
fn empty_auto_bin_excluded() {
    // The §19.11.1 worked example: auto bins auto[0,1], auto[2,3],
    // auto[4,5], auto[6,7]; ignoring {[0:1],[5:6]} leaves auto[],
    // auto[2,3], auto[4], auto[7], and auto[] does not contribute.
    let l = lines(
        r#"
module tb;
  bit [2:0] b;
  covergroup cg;
    cp: coverpoint b {
      option.auto_bin_max = 4;
      ignore_bins ig = { [0:1], [5:6] };
    }
  endgroup
  cg c1;
  int num, den;
  real r;
  initial begin
    c1 = new;
    b = 2; c1.sample();
    $display("one of three cp=%0.2f", c1.cp.get_inst_coverage());
    b = 4; c1.sample();
    b = 7; c1.sample();
    $display("cg inst=%0.2f type=%0.2f cp=%0.2f",
             c1.get_inst_coverage(), c1.get_coverage(), c1.cp.get_inst_coverage());
    num = 9; den = 9; r = c1.cp.get_inst_coverage(num, den);
    $display("cp counts r=%0.2f %0d/%0d", r, num, den);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "one of three cp=33.33");
    assert_line(&l, "cg inst=100.00 type=100.00 cp=100.00");
    assert_line(&l, "cp counts r=100.00 3/3");
}

#[test]
fn all_ignored_cross_excluded_from_parent() {
    let l = lines(
        r#"
module tb;
  int a, b, w;
  covergroup cg_excl;
    x:  coverpoint a { bins lo = {0}; }
    y:  coverpoint b { bins lo = {0}; }
    xy: cross x, y { ignore_bins i = binsof(x) && binsof(y); }
    z:  coverpoint w { bins lo = {0}; }
  endgroup
  covergroup cg_excl_w0;
    x:  coverpoint a { bins lo = {0}; bins hi = {1}; }
    y:  coverpoint b { bins lo = {0}; bins hi = {1}; }
    xy: cross x, y { option.weight = 0; ignore_bins i = binsof(x) && binsof(y); }
  endgroup
  cg_excl    c1;
  cg_excl_w0 c0;
  int num, den;
  real r;
  initial begin
    c1 = new;
    c0 = new;
    a = 0; b = 0; w = 0;
    c1.sample();
    c0.sample();
    // The excluded cross must not drag the parent average down: the
    // hit siblings alone give 100.0, and 50.0 when x/y are half hit.
    $display("parent inst=%0.2f", c1.get_inst_coverage());
    $display("parent w0 inst=%0.2f", c0.get_inst_coverage());
    // Direct queries: the cross's weight decides 0.0 vs 100.0.
    $display("cross w1 inst=%0.2f type=%0.2f", c1.xy.get_inst_coverage(), c1.xy.get_coverage());
    $display("cross w0 inst=%0.2f type=%0.2f", c0.xy.get_inst_coverage(), c0.xy.get_coverage());
    num = 9; den = 9; r = c1.xy.get_inst_coverage(num, den);
    $display("cross w1 counts r=%0.2f %0d/%0d", r, num, den);
    num = 9; den = 9; r = c0.xy.get_inst_coverage(num, den);
    $display("cross w0 counts r=%0.2f %0d/%0d", r, num, den);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "parent inst=100.00");
    assert_line(&l, "parent w0 inst=50.00");
    assert_line(&l, "cross w1 inst=0.00 type=0.00");
    assert_line(&l, "cross w0 inst=100.00 type=100.00");
    assert_line(&l, "cross w1 counts r=0.00 0/0");
    assert_line(&l, "cross w0 counts r=100.00 0/0");
}

#[test]
fn empty_auto_bin_excluded_from_cross_axis() {
    // The emptied auto bin is not a bin of the crossed coverpoint
    // either, so the cross has 3 products, not 4.
    let l = lines(
        r#"
module tb;
  bit [2:0] a;
  bit b;
  covergroup cg;
    ca: coverpoint a {
      option.auto_bin_max = 4;
      ignore_bins ig = { [0:1], [5:6] };
    }
    cb: coverpoint b { bins lo = {0}; }
    axb: cross ca, cb;
  endgroup
  cg c1;
  int num, den;
  real r;
  initial begin
    c1 = new;
    b = 0;
    a = 2; c1.sample();
    a = 4; c1.sample();
    a = 7; c1.sample();
    $display("cg inst=%0.2f cross=%0.2f", c1.get_inst_coverage(), c1.axb.get_inst_coverage());
    num = 9; den = 9; r = c1.axb.get_inst_coverage(num, den);
    $display("cross counts r=%0.2f %0d/%0d", r, num, den);
    $finish;
  end
endmodule
"#,
    );
    assert_line(&l, "cg inst=100.00 cross=100.00");
    assert_line(&l, "cross counts r=100.00 3/3");
}
