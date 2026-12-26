//! IEEE 1800-2023 §32.4.4: an SDF `INTERCONNECT` entry gives the rise delay
//! first and the fall delay second, and each edge takes its own. The same holds
//! for a `NETDELAY` on a net driven bit by bit.

use std::process::Command;

fn run(name: &str, annotate: &str, args: &[&str]) -> Vec<String> {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("sdf_interconnect_rise_fall_{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.sv"),
        format!(
            r#"`timescale 1ps/1ps
module bufc(output Z, input I);
  buf (Z, I);
  specify (I => Z) = (0, 0); endspecify
endmodule
module t;
  reg a = 0;
  wire n, slow_fall, slow_rise, no_rise, added;
  wire [1:0] bits;
  assign bits[0] = a;
  assign bits[1] = 1'b0;
  bufc drv(n, a);
  bufc u1(slow_fall, n), u2(slow_rise, n), u3(no_rise, n), u4(added, n);
  initial begin
    {annotate}
    #100 a = 1;
    #100 a = 0;
    #100 $finish;
  end
  always @(slow_fall) if ($time > 99) $display("T| slow_fall %b %0d", slow_fall, $time % 100);
  always @(slow_rise) if ($time > 99) $display("T| slow_rise %b %0d", slow_rise, $time % 100);
  always @(no_rise) if ($time > 99) $display("T| no_rise %b %0d", no_rise, $time % 100);
  always @(added) if ($time > 99) $display("T| added %b %0d", added, $time % 100);
  always @(bits) if ($time > 99) $display("T| bits %b %0d", bits, $time % 100);
endmodule
"#
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("d.sdf"),
        r#"(DELAYFILE (DESIGN "t") (DIVIDER /) (TIMESCALE 1ps)
  (CELL (CELLTYPE "t") (INSTANCE)
    (DELAY (ABSOLUTE
      (INTERCONNECT drv/Z u1/I (10) (30))
      (INTERCONNECT drv/Z u2/I (30) (10))
      (INTERCONNECT drv/Z u3/I (0) (20))
      (INTERCONNECT drv/Z u4/I (10) (30))
      (NETDELAY bits (10) (30))))
    (DELAY (INCREMENT (INTERCONNECT drv/Z u4/I (1) (2))))))"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--no-cache", "t.sv"])
        .args(args)
        .output()
        .expect("run xezim");
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines: Vec<_> = text
        .lines()
        .filter_map(|l| l.strip_prefix("T| "))
        .map(str::to_owned)
        .collect();
    lines.sort();
    lines
}

const EXPECTED: [&str; 10] = [
    "added 0 32",
    "added 1 11",
    "bits 00 30",
    "bits 01 10",
    "no_rise 0 20",
    "no_rise 1 0",
    "slow_fall 0 30",
    "slow_fall 1 10",
    "slow_rise 0 10",
    "slow_rise 1 30",
];

#[test]
fn sdf_annotate_gives_each_edge_its_own_wire_delay() {
    assert_eq!(run("task", r#"$sdf_annotate("d.sdf", t);"#, &[]), EXPECTED);
}

#[test]
fn command_line_sdf_gives_each_edge_its_own_wire_delay() {
    assert_eq!(run("cli", "", &["--sdf", "d.sdf"]), EXPECTED);
}
