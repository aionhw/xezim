//! §8.25: a property whose packed range reads a class parameter has the width
//! of its own specialization, whichever specialization is stored to first.
//! `3'd5` and `8'd5`, and `4'sd5` and `4'd5`, print alike and are different
//! values of a parameter without a type (§6.20.2). A real `5.0` prints apart
//! from `5` and has a width of its own as well.

/// Simulate `source` and return its `$display` lines.
fn lines(source: &str) -> Vec<String> {
    let sim = xezim::simulate(source, 100).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// Each pair of classes stores to its specializations in both orders, twice,
/// so that a width found for one is looked up for the other. `P - 6 < 0`
/// holds only for a signed `P` (§11.8.1). The lines are Verilator 5.046's.
#[test]
fn values_that_print_alike_size_a_property_apart() {
    let out = lines(
        r#"
class nbox #(parameter P = 3'd5); bit [$bits(P)-1:0] v; endclass
class wbox #(parameter P = 3'd5); bit [$bits(P)-1:0] v; endclass
class sfirst #(parameter P = 1); bit [int'(P - 6 < 0) * 6 + 5:0] v; endclass
class ufirst #(parameter P = 1); bit [int'(P - 6 < 0) * 6 + 5:0] v; endclass
class rfirst #(parameter P = 5); bit [int'(P / 2)-1:0] v; endclass
class ifirst #(parameter P = 5); bit [int'(P / 2)-1:0] v; endclass
module top;
  nbox #(3'd5) n3 = new;
  nbox #(8'd5) n8 = new;
  nbox #(16'd5) late;
  wbox #(8'd5) w8 = new;
  wbox #(3'd5) w3 = new;
  sfirst #(4'sd5) ss = new;
  sfirst #(4'd5) su = new;
  ufirst #(4'd5) uu = new;
  ufirst #(4'sd5) us = new;
  rfirst #(5.0) rr = new;
  rfirst #(5) ri = new;
  ifirst #(5) ii = new;
  ifirst #(5.0) ir = new;
  initial begin
    repeat (2) begin
      n3.v = '1; n8.v = '1; w8.v = '1; w3.v = '1;
      ss.v = '1; su.v = '1; uu.v = '1; us.v = '1;
      rr.v = '1; ri.v = '1; ii.v = '1; ir.v = '1;
    end
    $display("%0d %0d %0d %0d", $countones(n3.v), $countones(n8.v),
             $countones(w8.v), $countones(w3.v));
    $display("%0d %0d %0d %0d", $countones(ss.v), $countones(su.v),
             $countones(uu.v), $countones(us.v));
    $display("%0d %0d %0d %0d", $countones(rr.v), $countones(ri.v),
             $countones(ii.v), $countones(ir.v));
    // A specialization first used later in the run.
    #5 late = new;
    late.v = '1;
    n3.v = '0;
    n3.v = '1;
    $display("%0d %0d", $countones(late.v), $countones(n3.v));
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["3 8 8 3", "12 6 6 12", "3 2 2 3", "16 3"]);
}

/// §8.25, §23.10, §26.3: one class name in two packages, and a class whose
/// default comes from the parameter of its module instance. The lines are
/// Verilator 5.046's, but for `y.n`: Verilator gives it `pa::c`'s 10 bits,
/// and the declared 12 once the classes have different names.
#[test]
fn classes_of_one_name_in_two_scopes_keep_their_widths() {
    let out = lines(
        r#"
package pa;
  class c #(parameter int W = 4); bit [W-1:0] v; bit [W:0] n; endclass
endpackage
package pb;
  class c #(parameter int W = 6); bit [W-1:0] v; bit [W+2:0] n; endclass
endpackage
module sub #(parameter int M = 3);
  class k #(parameter int W = M);
    bit [W-1:0] v;
    bit [M+W-1:0] m;
  endclass
  k #(M + 2) o;
  k d;
  initial begin
    o = new;
    d = new;
    #M;
    repeat (3) begin
      o.v = '1; o.m = '1; d.v = '1; d.m = '1;
    end
    $display("%0d: %0d %0d %0d %0d", M, $countones(o.v), $countones(o.m),
             $countones(d.v), $countones(d.m));
  end
endmodule
module top;
  pa::c #(9) x = new;
  pb::c #(9) y = new;
  pa::c xd = new;
  pb::c yd = new;
  sub #(3) s3();
  sub #(7) s7();
  initial begin
    repeat (3) begin
      x.v = '1; y.v = '1; x.n = '1; y.n = '1;
      xd.v = '1; yd.v = '1; xd.n = '1; yd.n = '1;
    end
    $display("%0d %0d %0d %0d", $countones(x.v), $countones(y.v),
             $countones(x.n), $countones(y.n));
    $display("%0d %0d %0d %0d", $countones(xd.v), $countones(yd.v),
             $countones(xd.n), $countones(yd.n));
    #20 $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["9 9 10 12", "4 6 5 9", "3: 5 8 3 6", "7: 9 16 7 14"]);
}
