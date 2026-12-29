//! IEEE 1800-2023 §30.4, §30.5: a module path delays the output it names
//! whatever type the port has and whatever drives it. A path into an
//! `output logic` driven by a continuous assignment (or a gate) was
//! ignored: the output changed in the same time step as its input, while
//! the same module with a wire output delayed correctly.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100_000)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn a_path_delays_an_assign_driven_output_logic() {
    let out = lines(
        r#"
`timescale 1ns/1ps
module dut(input logic c, input logic d, output logic q, output logic r, output logic s);
  assign q = c;
  assign r = c & d;
  buf b1(s, c);
  specify
    (c => q) = (5, 7);
    (c => r) = (5, 7);
    (c => s) = (5, 7);
  endspecify
endmodule
module t;
  logic c = 0, d = 1;
  wire q, r, s;
  dut u(c, d, q, r, s);
  initial begin
    #10 c = 1;
    #4 $display("R t=%0t q=%b r=%b s=%b", $time, q, r, s);
    #2 $display("R t=%0t q=%b r=%b s=%b", $time, q, r, s);
    c = 0;
    #6 $display("R t=%0t q=%b r=%b s=%b", $time, q, r, s);
    #2 $display("R t=%0t q=%b r=%b s=%b", $time, q, r, s);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "R t=14000 q=0 r=0 s=0",
            "R t=16000 q=1 r=1 s=1",
            "R t=22000 q=1 r=1 s=1",
            "R t=24000 q=0 r=0 s=0",
        ]
    );
}

#[test]
fn conditional_and_ifnone_paths_delay_an_output_logic() {
    let out = lines(
        r#"
`timescale 1ns/1ps
module dut(input logic c, input logic en, output logic q);
  assign q = c;
  specify
    if (en) (c => q) = (5, 7);
    ifnone (c => q) = (2, 3);
  endspecify
endmodule
module t;
  logic c = 0, en = 1;
  wire q;
  dut u(c, en, q);
  initial begin
    #10 c = 1;
    #4 $display("R t=%0t q=%b", $time, q);
    #2 $display("R t=%0t q=%b", $time, q);
    en = 0;
    c = 0;
    #2 $display("R t=%0t q=%b", $time, q);
    #2 $display("R t=%0t q=%b", $time, q);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "R t=14000 q=0",
            "R t=16000 q=1",
            "R t=18000 q=1",
            "R t=20000 q=0",
        ]
    );
}
