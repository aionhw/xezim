//! IEEE 1800-2023 §7.4.5, §11.6.1, §11.8.2, §18.5: a fully indexed element
//! of a multidimensional unpacked array (`mv[0][0]` on `bit [63:0]
//! mv[1][2]`) is as wide as its element type, so in a comparison with a
//! narrower operand (`-1`, `~0`, `(2**W - 1)`) that operand is evaluated at
//! the element's 64 bits. The element was sized as 1 bit, or not at all, so
//! the operand stayed 32 bits and the comparison was false: in module code,
//! in a class method (instance, `this.`, static, 3-D) and in a constraint,
//! where randomize() then found no solution. A constant operand of a
//! constraint relation narrower than the relation (`v == (2**40 - 1)` on a
//! 64-bit `v`, scalar or element) is also evaluated at the relation's width:
//! the solver took its self-determined 32-bit value and failed.

const SRC: &str = r#"
module m;
  localparam int unsigned W = 64;
  typedef bit [63:0] u64;
  bit [63:0] mv[1][2];
  bit [63:0] m3[1][1][2];
  logic [63:0] lv[2][2];
  class c2;  rand u64 cv[1][1];    constraint k { cv[0][0] == (2**W-1); } endclass
  class c40; rand u64 cv[2][2];    constraint k { foreach (cv[i, j]) cv[i][j] == (2**40-1); } endclass
  class c3d; rand u64 cv[1][1][1]; constraint k { cv[0][0][0] == ~0; } endclass
  class cgt; rand u64 cv[1][1];    constraint k { cv[0][0] > (2**40); cv[0][0] < (2**40 + 4); } endclass
  class s1;  rand u64 v;           constraint k { v == (2**40-1); } endclass
  class s2;  rand u64 cv[2];       constraint k { foreach (cv[i]) cv[i] == (2**40-1); } endclass
  class pc;
    u64 pv[1][2];
    static u64 sv[1][1];
    u64 p3[1][1][1];
    function string chk();
      int i = 0, j = 1;
      pv[0][0] = '1; pv[0][1] = 64'h1_0000_0000; sv[0][0] = '1; p3[0][0][0] = '1;
      return $sformatf("class -1=%0d ~0=%0d pow=%0d dyn=%0d this=%0d static=%0d 3d=%0d lt=%0d",
        pv[0][0] == -1, pv[0][0] == ~0, pv[0][0] == (2**W-1), pv[i][j] > 32'hffff_ffff,
        this.pv[0][0] == -1, sv[0][0] == -1, p3[0][0][0] == -1, pv[0][1] < 1);
    endfunction
  endclass
  initial begin
    int i = 0, j = 1;
    c2 a = new; c40 b = new; c3d c = new; cgt d = new; s1 e = new; s2 f = new; pc p = new;
    mv[0][0] = '1; mv[0][1] = 64'h1_0000_0000; m3[0][0][1] = '1; lv[1][0] = '1;
    $display("T|module -1=%0d ~0=%0d pow=%0d dyn=%0d 3d=%0d logic=%0d lt=%0d",
      mv[0][0] == -1, mv[0][0] == ~0, mv[0][0] == (2**W-1), mv[i][j] > 32'hffff_ffff,
      m3[0][0][1] == -1, lv[1][0] == -1, mv[0][1] < 1);
    if (mv[0][0] != -1) $display("T|module if wrong");
    $display("T|%s", p.chk());
    $display("T|rand 2-D %0d %h", a.randomize(), a.cv[0][0]);
    $display("T|rand foreach %0d %h %h", b.randomize(), b.cv[0][1], b.cv[1][0]);
    $display("T|rand 3-D %0d %h", c.randomize(), c.cv[0][0][0]);
    $display("T|rand range %0d %0d", d.randomize(),
      d.cv[0][0] > 64'h100_0000_0000 && d.cv[0][0] < 64'h100_0000_0004);
    $display("T|rand scalar %0d %h", e.randomize(), e.v);
    $display("T|rand 1-D foreach %0d %h", f.randomize(), f.cv[1]);
  end
endmodule
"#;

#[test]
fn element_compares_and_constraints_use_the_element_width() {
    let sim = xezim::simulate(SRC, 10).expect("simulate");
    let got: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("T|"))
        .collect();
    assert_eq!(
        got,
        [
            "module -1=1 ~0=1 pow=1 dyn=1 3d=1 logic=1 lt=0",
            "class -1=1 ~0=1 pow=1 dyn=1 this=1 static=1 3d=1 lt=0",
            "rand 2-D 1 ffffffffffffffff",
            "rand foreach 1 000000ffffffffff 000000ffffffffff",
            "rand 3-D 1 ffffffffffffffff",
            "rand range 1 1",
            "rand scalar 1 000000ffffffffff",
            "rand 1-D foreach 1 000000ffffffffff",
        ],
        "{:?}",
        sim.output
    );
}
