//! IEEE 1800-2017 §8.25, §5.8, §23.10: a value argument of a typedef of a
//! class specialization that is a time literal or a real-valued constant
//! expression over module parameters (`typedef A #(.TT(48ns)) a_t;`,
//! `.TT(6*CyclTime*0.8)`) is the value it names, scaled to the time unit as
//! when it is written in the specialization itself. The typedef kept the
//! class's default. `time` is an integral type, so 1.5ns in a 1ns unit
//! rounds to 2 units, as it does when written in the specialization.

#[test]
fn typedef_specialization_takes_time_arguments() {
    let src = r#"
`timescale 1ns/1ps
class A #(parameter time TT = 8ns);
  static function void show(string s); $display("T|%s TT=%0t", s, TT); endfunction
endclass
module t;
  localparam time CyclTime = 10ns;
  localparam int unsigned M = 2;
  typedef A #(.TT(48ns)) a_tlit_t;
  typedef A #(48ns)      a_tpos_t;
  typedef A #(.TT(6*CyclTime*0.8)) a_lp_t;
  typedef A #(.TT(1.5ns)) a_frac_t;
  initial begin
    A#(.TT(48ns))::show("direct");
    A#(.TT(1.5ns))::show("direct fraction");
    a_tlit_t::show("named");
    a_tpos_t::show("positional");
    a_lp_t::show("expression");
    a_frac_t::show("fraction");
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate time specialization argument");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(
        got,
        [
            "T|direct TT=48000",
            "T|direct fraction TT=2000",
            "T|named TT=48000",
            "T|positional TT=48000",
            "T|expression TT=48000",
            "T|fraction TT=2000",
        ]
    );
}
