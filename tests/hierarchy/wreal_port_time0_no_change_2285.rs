//! IEEE 1800-2023 §9.4.2, §10.3: a real-valued net (`wreal`) collapsed
//! through a port holds 0.0 before time 0, not X or Z. Its time-0 update
//! to 0.0 is no change of value and must not wake `@(net)`; an update to
//! a nonzero value at time 0 must, once. (#2285)

use xezim::simulate;

fn out_lines(src: &str) -> Vec<String> {
    simulate(src, 1000)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .collect()
}

#[test]
fn wreal_output_port_unchanged_at_time0_does_not_fire() {
    let src = r#"
module dut(output wreal o);
  real d;
  assign o = d;
  initial #5 d = 3.3;
endmodule
module t;
  wreal y;
  dut u(.o(y));
  always @(y) $display("Y %0t %g", $time, y);
endmodule
"#;
    assert_eq!(out_lines(src), vec!["Y 5 3.3".to_string()]);
}

#[test]
fn wreal_output_port_set_at_time0_fires_once() {
    let src = r#"
module dut(output wreal o);
  real d;
  assign o = d;
  initial d = 3.3;
endmodule
module t;
  wreal y;
  dut u(.o(y));
  always @(y) $display("Y %0t %g", $time, y);
endmodule
"#;
    assert_eq!(out_lines(src), vec!["Y 0 3.3".to_string()]);
}

#[test]
fn wreal_input_port_unchanged_at_time0_does_not_fire() {
    let src = r#"
module kid(input wreal i);
  always @(i) $display("I %0t %g", $time, i);
endmodule
module t;
  real d;
  wreal w;
  assign w = d;
  kid k(.i(w));
  initial #5 d = 1.5;
endmodule
"#;
    assert_eq!(out_lines(src), vec!["I 5 1.5".to_string()]);
}
