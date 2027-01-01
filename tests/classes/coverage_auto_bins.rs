//! §19.5.1/§19.6 — coverage of AUTO-binned coverpoints and crosses must be the
//! fraction of auto bins hit, NOT 100% the moment anything is sampled. A 3-bit
//! coverpoint has 8 auto bins; a 2x2-bit cross has 16.

use xezim::simulate;

fn cov(src: &str) -> String {
    let sim = simulate(src, 1000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn auto_bin_coverpoint_is_fraction_hit() {
    let o = cov(r#"
module t;
  bit [2:0] a;
  covergroup cg; cp: coverpoint a; endgroup
  cg c = new;
  initial begin
    a=0; c.sample(); a=3; c.sample(); a=7; c.sample();
    $display("COV=%0.2f", c.get_coverage());
    $finish;
  end
endmodule
"#);
    assert!(
        o.contains("COV=37.50"),
        "3 of 8 auto bins = 37.5%; got: {}",
        o
    );
}

#[test]
fn auto_cross_coverage_is_fraction_hit() {
    let o = cov(r#"
module t;
  bit [1:0] a, b;
  covergroup cg; ca: coverpoint a; cb: coverpoint b; axb: cross ca, cb; endgroup
  cg c = new;
  initial begin
    a=0;b=0; c.sample(); a=1;b=2; c.sample();
    // ca=2/4=50, cb=2/4=50, axb=2/16=12.5 -> mean 37.5
    $display("COV=%0.2f", c.get_coverage());
    $finish;
  end
endmodule
"#);
    assert!(
        o.contains("COV=37.50"),
        "cross must count 2 of 16 bins; got: {}",
        o
    );
}

/// §19.7 option.at_least = N: a bin is covered only when hit >= N times.
#[test]
fn option_at_least_gates_bin_coverage() {
    let o = cov(r#"
module t;
  bit [1:0] a;
  covergroup cg;
    option.at_least = 2;
    cp: coverpoint a { bins b0={0}; bins b1={1}; }
  endgroup
  cg c = new;
  initial begin
    a=0; c.sample();               // b0 hit once (needs 2)
    a=1; c.sample(); c.sample();   // b1 hit twice -> covered
    $display("COV=%0.2f", c.get_coverage());
    $finish;
  end
endmodule
"#);
    assert!(
        o.contains("COV=50.00"),
        "at_least=2: only b1 covered -> 50%; got: {}",
        o
    );
}

/// §19.7 option.weight: coverpoints are weighted in the covergroup mean.
#[test]
fn option_weight_reweights_the_mean() {
    let o = cov(r#"
module t;
  bit [1:0] a, b;
  covergroup cg;
    ca: coverpoint a { option.weight=3; bins x={0}; }               // 100%
    cb: coverpoint b { option.weight=1; bins y={1}; bins z={2}; }   // 0%
  endgroup
  cg c = new;
  initial begin a=0; b=0; c.sample(); $display("COV=%0.2f", c.get_coverage()); $finish; end
endmodule
"#);
    assert!(
        o.contains("COV=75.00"),
        "weighted (3*100+1*0)/4 = 75; got: {}",
        o
    );
}

/// §19.5.3: an enum coverpoint's automatic bins are one per named
/// constant (the cardinality), not bins over the base type's width:
/// sampling one of three values is 33.33%, all three is 100%, and an
/// offset enumeration has no bin for values it does not name.
#[test]
fn enum_coverpoint_auto_bins_are_cardinality() {
    let o = cov(r#"
module t;
  typedef enum {A, B, C} e_t;
  typedef enum {RED = 1, GREEN = 2, BLUE = 3} rgb_t;
  e_t e; rgb_t rgb;
  covergroup cg_e;   cp: coverpoint e;   endgroup
  covergroup cg_rgb; cp: coverpoint rgb; endgroup
  cg_e h1; cg_rgb h2;
  int num, den;
  initial begin
    h1 = new; h2 = new;
    e = A; h1.sample();
    $display("E1=%0.2f", h1.cp.get_inst_coverage());
    void'(h1.cp.get_inst_coverage(num, den));
    $display("EBINS=%0d/%0d", num, den);
    e = B; h1.sample(); e = C; h1.sample();
    $display("E3=%0.2f", h1.get_inst_coverage());
    rgb = RED; h2.sample();
    void'(h2.cp.get_inst_coverage(num, den));
    $display("RGBBINS=%0d/%0d", num, den);
    rgb = GREEN; h2.sample(); rgb = BLUE; h2.sample();
    $display("RGB3=%0.2f", h2.get_inst_coverage());
    $finish;
  end
endmodule
"#);
    for want in ["E1=33.33", "EBINS=1/3", "E3=100.00", "RGBBINS=1/3", "RGB3=100.00"] {
        assert!(o.contains(want), "want {want}; got: {o}");
    }
}

/// §19.5.3: `option.auto_bin_max` enters only the non-enum branch, so
/// it does not cap an enum coverpoint's bins (coverpoint- or
/// covergroup-level), while it still caps an integral coverpoint.
#[test]
fn auto_bin_max_does_not_apply_to_enum_coverpoint() {
    let o = cov(r#"
module t;
  typedef enum {A, B, C} e_t;
  e_t e;
  bit [2:0] v;
  covergroup cg_cp;  cp: coverpoint e { option.auto_bin_max = 2; } endgroup
  covergroup cg_cg;  option.auto_bin_max = 2; cp: coverpoint e; endgroup
  covergroup cg_ctl; cp: coverpoint v { option.auto_bin_max = 2; } endgroup
  cg_cp h1; cg_cg h2; cg_ctl h3;
  int num, den;
  initial begin
    h1 = new; h2 = new; h3 = new;
    e = A; h1.sample(); h2.sample();
    void'(h1.cp.get_inst_coverage(num, den));
    $display("CPBINS=%0d/%0d", num, den);
    void'(h2.cp.get_inst_coverage(num, den));
    $display("CGBINS=%0d/%0d", num, den);
    v = 0; h3.sample();
    void'(h3.cp.get_inst_coverage(num, den));
    $display("CTLBINS=%0d/%0d", num, den);
    $finish;
  end
endmodule
"#);
    for want in ["CPBINS=1/3", "CGBINS=1/3", "CTLBINS=1/2"] {
        assert!(o.contains(want), "want {want}; got: {o}");
    }
}

/// §19.5.3/§19.6: sparse and negative constants bin by value, a
/// sampled value naming no constant hits no bin, a crossed enum
/// variable's implicit coverpoint has cardinality-many bins, and
/// `ignore_bins` removes one automatic bin.
#[test]
fn enum_auto_bins_sparse_cross_and_ignore() {
    let o = cov(r#"
module t;
  typedef enum int {P = -2, Q = 5, R = 9} sparse_t;
  typedef enum {A, B, C} e_t;
  sparse_t sp; e_t e; bit b;
  covergroup cg_sp; cp: coverpoint sp; endgroup
  covergroup cg_x;  cx: cross e, b; endgroup
  covergroup cg_ig; cp: coverpoint e { ignore_bins ig = {C}; } endgroup
  cg_sp h1; cg_x h2; cg_ig h3;
  int num, den;
  initial begin
    h1 = new; h2 = new; h3 = new;
    sp = P; h1.sample();
    sp = sparse_t'(7); h1.sample();
    void'(h1.cp.get_inst_coverage(num, den));
    $display("SPBINS=%0d/%0d", num, den);
    sp = Q; h1.sample(); sp = R; h1.sample();
    $display("SP3=%0.2f", h1.get_inst_coverage());
    e = A; b = 0; h2.sample();
    void'(h2.cx.get_inst_coverage(num, den));
    $display("XBINS=%0d/%0d", num, den);
    e = A; h3.sample();
    void'(h3.cp.get_inst_coverage(num, den));
    $display("IGBINS=%0d/%0d", num, den);
    $finish;
  end
endmodule
"#);
    for want in ["SPBINS=1/3", "SP3=100.00", "XBINS=1/6", "IGBINS=1/2"] {
        assert!(o.contains(want), "want {want}; got: {o}");
    }
}

/// §19.5.3 in a class: an embedded covergroup over an enum property,
/// and a covergroup formal of enum type.
#[test]
fn enum_auto_bins_class_property_and_formal() {
    let o = cov(r#"
module t;
  typedef enum {IDLE, RUN, DONE} st_t;
  class c;
    st_t st;
    covergroup cg; cp: coverpoint st; endgroup
    function new(); cg = new; endfunction
  endclass
  covergroup cg_f (st_t s); cp: coverpoint s; endgroup
  c o; cg_f h;
  int num, den;
  initial begin
    o = new; h = new(IDLE);
    o.st = RUN; o.cg.sample();
    void'(o.cg.cp.get_inst_coverage(num, den));
    $display("CLSBINS=%0d/%0d", num, den);
    h.sample();
    void'(h.cp.get_inst_coverage(num, den));
    $display("FBINS=%0d/%0d", num, den);
    $finish;
  end
endmodule
"#);
    for want in ["CLSBINS=1/3", "FBINS=1/3"] {
        assert!(o.contains(want), "want {want}; got: {o}");
    }
}

/// §19.6.1.2: a cross `with` bin over wide implicit coverpoints
/// (`cross a, b` with `int a, b`, whose automatic bins each span
/// millions of values) completes and selects the sampled tuple
/// instead of enumerating bin values product by product.
#[test]
fn cross_with_wide_implicit_coverpoints_completes() {
    let o = cov(r#"
module t;
  int a = 2, b = 2;
  covergroup cg;
    ca: coverpoint a { bins lo = {[0:3]}; }
    cb: coverpoint b { bins lo = {[0:3]}; }
    X: cross a, b { bins c = X with (a == b); }
  endgroup
  cg h = new;
  initial begin
    h.sample();
    $display("XWITH cov>0=%0d", h.get_inst_coverage() > 0);
    a = 5; b = 9; h.sample();
    $display("XWITH2 cov>0=%0d", h.get_inst_coverage() > 0);
    $finish;
  end
endmodule
"#);
    for want in ["XWITH cov>0=1", "XWITH2 cov>0=1"] {
        assert!(o.contains(want), "want {want}; got: {o}");
    }
}
