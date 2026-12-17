//! IEEE 1800-2023 §30.4: a module path delays the module's output port
//! whatever drives it. With the port an `output reg` written by a procedure,
//! the edge-sensitive path `(posedge clk => (q +: d)) = 3` was not applied:
//! `q` changed at the clock edge, while the same module with a `wire` output
//! driven by an `assign` changed 3 later.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulation failed")
        .output
        .iter()
        .map(|o| o.message.trim().to_string())
        .filter(|l| l.starts_with("R "))
        .collect()
}

#[test]
fn an_edge_path_delays_a_procedurally_written_output_reg() {
    let out = lines(
        r#"
`timescale 1ns/1ps
module ffs (input clk, d, output reg q);
  always @(posedge clk) q <= d;
  specify (posedge clk => (q +: d)) = (3, 3); endspecify
endmodule
module ffw (input clk, d, output q);
  reg r;
  always @(posedge clk) r <= d;
  assign q = r;
  specify (posedge clk => (q +: d)) = (3, 3); endspecify
endmodule
module t;
  reg clk = 0, d = 0; logic qs; wire qw;
  ffs us (clk, d, qs);
  ffw uw (clk, d, qw);
  always @(qs) $display("R qs=%b t=%0t", qs, $time);
  always @(qw) $display("R qw=%b t=%0t", qw, $time);
  initial begin #5 d = 1; #5 clk = 1; #10 clk = 0; d = 0; #10 clk = 1; #10; end
endmodule
"#,
    );
    let mut out = out;
    out.sort();
    assert_eq!(
        out,
        [
            "R qs=0 t=33000",
            "R qs=1 t=13000",
            "R qw=0 t=33000",
            "R qw=1 t=13000",
        ]
    );
}

#[test]
fn a_procedural_output_path_keeps_internal_reads_immediate() {
    let out = lines(r#"
`timescale 1ns/1ps
module dut(input clk, d, output reg q);
  wire mirror = q;
  always @(posedge clk) q <= d;
  always @(mirror) $display("R internal=%b t=%0t", mirror, $time);
  specify (posedge clk => (q +: d)) = 3; endspecify
endmodule
module t;
  reg clk = 0, d = 1;
  wire q;
  dut u(clk,d,q);
  always @(q) $display("R external=%b t=%0t", q, $time);
  initial begin #10 clk = 1; #10 $finish; end
endmodule
"#);
    assert_eq!(out, ["R internal=1 t=10000", "R external=1 t=13000"]);
}
