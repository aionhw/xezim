//! IEEE 1800-2023 §30.7: the pulse controls of a specify block.
//! `showcancelled` and `pulsestyle_ondetect` were ignored, and `+pathpulse`
//! applies the `PATHPULSE$` limits, which are ignored without it.

use std::process::Command;

fn run(case: &str, src: &str, args: &[&str]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_pulse_{case}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.sv"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .arg("--no-cache")
        .args(args)
        .arg("t.sv")
        .output()
        .expect("run xezim");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        text.contains("DONE"),
        "{case}: {text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut lines: Vec<String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("T "))
        .map(str::to_string)
        .collect();
    // Outputs that change together print in any order.
    lines.sort_by_key(|l| {
        let (t, rest) = l.split_once(' ').unwrap();
        (t.parse::<u64>().unwrap(), rest.to_string())
    });
    lines
}

/// §30.7.4.2, Figure 30-7 (a pulse shorter than the difference between the
/// rise and fall delays) and Figure 30-8 (two inputs with different delays).
const CANCELLED: &str = r#"`timescale 1ns/1ns
module buf_default(input a, output y);
  buf (y, a);
  specify (a => y) = (6, 4); endspecify
endmodule
module buf_no(input a, output y);
  buf (y, a);
  specify showcancelled y; noshowcancelled y; (a => y) = (6, 4); endspecify
endmodule
module buf_event(input a, output y);
  buf (y, a);
  specify showcancelled y; (a => y) = (6, 4); endspecify
endmodule
module buf_detect(input a, output y);
  buf (y, a);
  specify showcancelled y; pulsestyle_ondetect y; (a => y) = (6, 4); endspecify
endmodule
module nand_default(input a, b, output y);
  nand (y, a, b);
  specify (a => y) = 10; (b => y) = 14; endspecify
endmodule
module nand_event(input a, b, output y);
  nand (y, a, b);
  specify showcancelled y; (a => y) = 10; (b => y) = 14; endspecify
endmodule
module nand_detect(input a, b, output y);
  nand (y, a, b);
  specify
    pulsestyle_ondetect y; showcancelled y;
    (a => y) = 10; (b => y) = 14;
  endspecify
endmodule
module tb;
  reg i = 0, a = 1, b = 0;
  wire bd, bn, be, bt, nd, ne, nt;
  buf_default u1(i, bd); buf_no u2(i, bn); buf_event u3(i, be); buf_detect u4(i, bt);
  nand_default u5(a, b, nd); nand_event u6(a, b, ne); nand_detect u7(a, b, nt);
  always @(bd) if ($time > 50) $display("T %0t buf_default=%b", $time, bd);
  always @(bn) if ($time > 50) $display("T %0t buf_no=%b", $time, bn);
  always @(be) if ($time > 50) $display("T %0t buf_event=%b", $time, be);
  always @(bt) if ($time > 50) $display("T %0t buf_detect=%b", $time, bt);
  always @(nd) if ($time > 50) $display("T %0t nand_default=%b", $time, nd);
  always @(ne) if ($time > 50) $display("T %0t nand_event=%b", $time, ne);
  always @(nt) if ($time > 50) $display("T %0t nand_detect=%b", $time, nt);
  initial begin
    #110 i = 1; #1 i = 0;           // at the output: 1 at 116, 0 at 115
    #99 b = 1; #2 a = 0;            // 210, 212: 0 at 224, 1 at 222
    #50 $display("DONE"); $finish;
  end
endmodule
"#;

#[test]
fn cancelled_pulses_show_as_x_with_showcancelled() {
    assert_eq!(
        run("cancelled", CANCELLED, &[]),
        [
            "111 buf_detect=x",
            "115 buf_event=x",
            "116 buf_detect=0",
            "116 buf_event=0",
            "212 nand_detect=x",
            "222 nand_event=x",
            "224 nand_detect=1",
            "224 nand_event=1",
        ]
    );
}

/// §30.7.1: with limits (3, 7) a pulse under 3 vanishes, one under 7 is x
/// and a longer one passes; one value sets both limits.
const LIMITS: &str = r#"`timescale 1ns/1ps
module both(input a, output y);
  assign y = a;
  specify specparam PATHPULSE$a$y = (3, 7), tp = 10; (a => y) = tp; endspecify
endmodule
module detect(input a, output y);
  assign y = a;
  specify
    specparam PATHPULSE$ = (3, 7);
    pulsestyle_ondetect y;
    (a => y) = 10;
  endspecify
endmodule
module one(input a, output y);
  assign y = a;
  specify specparam PATHPULSE$ = 3; (a => y) = 10; endspecify
endmodule
module bus(input [1:0] a, output [1:0] y);
  assign y = a;
  specify specparam PATHPULSE$ = (3, 7); (a => y) = 10; endspecify
endmodule
module tb;
  reg a = 0; reg [1:0] v = 0;
  wire y1, y2, y3; wire [1:0] y4;
  both u1(a, y1); detect u2(a, y2); one u3(a, y3); bus u4(v, y4);
  always @(y1) if ($time > 50) $display("T %0d both=%b", $time, y1);
  always @(y2) if ($time > 50) $display("T %0d detect=%b", $time, y2);
  always @(y3) if ($time > 50) $display("T %0d one=%b", $time, y3);
  always @(y4) if ($time > 50) $display("T %0d bus=%b", $time, y4);
  initial begin
    #100 a = 1; #2 a = 0;
    #98 a = 1; #5 a = 0;            // 200, 205
    #95 a = 1; #8 a = 0;            // 300, 308
    #92 v = 2'b11; #5 v = 2'b10;    // 400, 405: only bit 0 has a pulse
    #50 $display("DONE"); $finish;
  end
endmodule
"#;

#[test]
fn pathpulse_limits_apply_with_the_switch() {
    assert_eq!(
        run("limits", LIMITS, &["+pathpulse"]),
        [
            "205 detect=x",
            "210 both=x",
            "210 one=1",
            "215 both=0",
            "215 detect=0",
            "215 one=0",
            "310 both=1",
            "310 detect=1",
            "310 one=1",
            "318 both=0",
            "318 detect=0",
            "318 one=0",
            "410 bus=1x",
            "415 bus=10",
        ]
    );
}

#[test]
fn pathpulse_limits_are_ignored_by_default() {
    assert_eq!(run("ignored", LIMITS, &[]), ["410 bus=10"]);
}

/// §30.6 and §30.7.3: pulse filtering must not add the primitive delay
/// a second time. Both changes reach the output six ticks after the input.
#[test]
fn pulse_control_counts_distributed_delay_once() {
    let src = r#"`timescale 1ns/1ns
module path(input a,output y);
  wire m;
  buf #2 (m,a);
  buf (y,m);
  specify
    specparam PATHPULSE$a$y = (1, 2);
    (a => y) = 6;
  endspecify
endmodule
module tb;
  reg a=0;
  wire y;
  path u(a,y);
  always @(y) $display("T %0t %b", $time, y);
  initial begin #10 a=1; #20 $display("DONE"); $finish; end
endmodule
"#;
    assert_eq!(run("distributed", src, &["+pathpulse"]), ["6 0", "16 1"]);
}
