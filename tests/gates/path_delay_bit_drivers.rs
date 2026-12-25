//! §30.4: a module path delays an output however the module drives it. The
//! delay was lost when each driver covered only some bits of the output.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 1_000_000).expect("simulate failed");
    let mut out: Vec<String> = sim
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|m| m.starts_with("n "))
        .collect();
    out.sort();
    out
}

fn design(drivers: &str) -> String {
    format!(
        r#"
`timescale 1ns/1ns
primitive u_buf(output o, input i);
  table 0 : 0; 1 : 1; endtable
endprimitive
module cell_b(input a, b, output [1:0] y);
  {drivers}
  specify (a => y[0]) = 5; (b => y[1]) = 7; endspecify
endmodule
module cell_w(input a, b, output [1:0] y);
  {drivers}
  specify (a, b *> y) = 5; endspecify
endmodule
module tb;
  reg a = 0, b = 0;
  wire [1:0] yb, yw;
  cell_b ub(a, b, yb);
  cell_w uw(a, b, yw);
  always @(yb) if ($time > 10) $display("n yb %0t %b", $time, yb);
  always @(yw) if ($time > 10) $display("n yw %0t %b", $time, yw);
  initial begin
    #20 a = 1;
    #20 b = 1;
    #20 a = 0;
    #10 b = 0;
    #20 a = 1; #2 a = 0;       // 90, 92: narrower than the delay
    #20 $finish;
  end
endmodule
"#
    )
}

#[test]
fn bit_drivers_take_the_path_delay() {
    for drivers in [
        "assign y = {b, a};",
        "assign y[0] = a; assign y[1] = b;",
        "assign y[0:0] = a; assign y[1] = b & (a | ~a);",
        "assign {y[1], y[0]} = {b, a};",
        "buf (y[0], a); buf (y[1], b);",
        "u_buf (y[0], a); u_buf (y[1], b);",
    ] {
        let out = lines(&design(drivers));
        let yw: Vec<&str> = out
            .iter()
            .filter_map(|l| l.strip_prefix("n yw "))
            .collect();
        assert_eq!(yw, ["25 01", "45 11", "65 10", "75 00"], "{drivers}: {out:?}");
        let yb: Vec<&str> = out
            .iter()
            .filter_map(|l| l.strip_prefix("n yb "))
            .collect();
        assert_eq!(yb, ["25 01", "47 11", "65 10", "77 00"], "{drivers}: {out:?}");
    }
}
