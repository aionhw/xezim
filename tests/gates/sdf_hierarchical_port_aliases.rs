//! Hierarchical SDF IOPATH annotation through module port aliases.
//! The SDF cell is the outer wrapper; the specify path is in the leaf cell.
//! Exercise both one-level and two-level wrapper hierarchies.

use std::path::PathBuf;
use std::process::Command;

const SDF: &str = r#"
(DELAYFILE
  (SDFVERSION "3.0")
  (DESIGN "tb")
  (TIMESCALE 1ps)
  (CELL
    (CELLTYPE "wrapper")
    (INSTANCE)
    (DELAY
      (ABSOLUTE
        (IOPATH A Y (109:109:109) (138:138:138))
      )
    )
  )
)
"#;

fn run(case: &str, src: &str) -> String {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("sdf_hierarchical_port_aliases")
        .join(case);

    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    std::fs::write(dir.join("d.sdf"), SDF).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "--no-cache", "-s", "tb", "tb.sv"])
        .output()
        .expect("run xezim");

    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));

    assert!(output.status.success(), "{case} failed:\n{text}");
    text
}

fn check_hierarchical_iopath(case: &str, src: &str) {
    let output = run(case, src);

    assert!(
        output.contains("238 ps Y=0"),
        "{case}: falling transition did not receive the 138 ps SDF delay:\n{output}"
    );
    assert!(
        output.contains("509 ps Y=1"),
        "{case}: rising transition did not receive the 109 ps SDF delay:\n{output}"
    );
    assert!(
        !output.contains("matched no path"),
        "{case}: SDF IOPATH was not matched:\n{output}"
    );
}

const ONE_LEVEL: &str = r#"
`timescale 1ps/1ps

module leaf(input A, output Y);
  assign Y = ~A;
  specify (A => Y) = (0, 0); endspecify
endmodule

module wrapper(input A, output Y);
  leaf base(.A(A), .Y(Y));
endmodule

module tb;
  reg A = 0;
  wire Y;

  wrapper dut(.A(A), .Y(Y));

  initial begin
    $sdf_annotate("d.sdf", dut);
    $timeformat(-12, 0, " ps", 10);
    #100 A = 1;
    #300 A = 0;
    #200 $finish;
  end

  always @(Y)
    if ($time > 0) $display("%0t Y=%b", $time, Y);
endmodule
"#;

const TWO_LEVEL: &str = r#"
`timescale 1ps/1ps

module leaf(input A, output Y);
  assign Y = ~A;
  specify (A => Y) = (0, 0); endspecify
endmodule

module stage1(input A, output Y);
  leaf base(.A(A), .Y(Y));
endmodule

module wrapper(input A, output Y);
  stage1 stage(.A(A), .Y(Y));
endmodule

module tb;
  reg A = 0;
  wire Y;

  wrapper dut(.A(A), .Y(Y));

  initial begin
    $sdf_annotate("d.sdf", dut);
    $timeformat(-12, 0, " ps", 10);
    #100 A = 1;
    #300 A = 0;
    #200 $finish;
  end

  always @(Y)
    if ($time > 0) $display("%0t Y=%b", $time, Y);
endmodule
"#;

#[test]
fn sdf_iopath_resolves_through_one_level_of_port_aliases() {
    check_hierarchical_iopath("one_level", ONE_LEVEL);
}

#[test]
fn sdf_iopath_resolves_through_two_levels_of_port_aliases() {
    check_hierarchical_iopath("two_level", TWO_LEVEL);
}
