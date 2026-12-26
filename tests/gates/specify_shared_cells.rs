//! §30.4, §31, §32.4: the instances of a cell share the module paths and
//! timing checks of its specify block. What differs between them stays their
//! own: delays and limits that depend on a parameter, the nets that the
//! conditions read, and what SDF annotates to one instance.
use std::process::Command;

const CELL: &str = "`timescale 1ns/1ps
module c #(parameter D = 1)(input a, en, ck, output y);
  buf (y, a);
  specify
    specparam tpd = D;
    if (en) (a => y) = (tpd, tpd);
    if (!en) (a => y) = (tpd + 5, tpd + 5);
    $setup(a, posedge ck &&& en, D);
  endspecify
endmodule
";

/// Run `tb`; the `R` lines and `V <instance> <time>` of each violation.
fn run(tag: &str, tb: &str, sdf: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_shared_cells_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.sv"), CELL.to_string() + tb).unwrap();
    std::fs::write(dir.join("t.sdf"), sdf).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "--no-cache", "-s", "tb", "t.sv"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    let mut lines: Vec<String> = text
        .lines()
        .filter_map(|l| {
            if let Some((_, rest)) = l.split_once(" violation in ") {
                return Some(format!("V {}", rest.split(' ').next()?));
            }
            l.trim().starts_with("R ").then(|| l.trim().to_string())
        })
        .collect();
    lines.sort();
    lines
}

/// Each instance uses its own parameters and its own `en`.
#[test]
fn parameters_and_conditions_are_those_of_the_instance() {
    let tb = "module tb;
  reg a = 0, ck = 0; wire y1, y2, y3, y4;
  c #(1) u1(a, 1'b1, ck, y1);
  c #(2) u2(a, 1'b1, ck, y2);
  c #(1) u3(a, 1'b0, ck, y3);
  c #(2) u4(a, 1'b0, ck, y4);
  always @(posedge y1) $display(\"R y1 %0t\", $time);
  always @(posedge y2) $display(\"R y2 %0t\", $time);
  always @(posedge y3) $display(\"R y3 %0t\", $time);
  always @(posedge y4) $display(\"R y4 %0t\", $time);
  // 1.5 ns before the clock: too late for the limit of 2 only.
  initial begin #20 a = 1; #1.5 ck = 1; #20 $finish; end
endmodule
";
    assert_eq!(
        run("param", tb, ""),
        ["R y1 21000", "R y2 22000", "R y3 26000", "R y4 27000", "V tb.u2"]
    );
}

/// SDF for one instance leaves the others as they are.
#[test]
fn annotating_one_instance_changes_no_other() {
    let tb = "module tb;
  reg a = 0, ck = 0; wire y1, y2, y3;
  c u1(a, 1'b1, ck, y1);
  c u2(a, 1'b1, ck, y2);
  c u3(a, 1'b1, ck, y3);
  initial $sdf_annotate(\"t.sdf\");
  always @(posedge y1) $display(\"R y1 %0t\", $time);
  always @(posedge y2) $display(\"R y2 %0t\", $time);
  always @(posedge y3) $display(\"R y3 %0t\", $time);
  initial begin #20 a = 1; #1.5 ck = 1; #20 $finish; end
endmodule
";
    let sdf = "(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"tb\") (TIMESCALE 1ns)
(CELL (CELLTYPE \"c\") (INSTANCE u2)
  (DELAY (ABSOLUTE (COND en (IOPATH a y (4:4:4) (4:4:4)))))
  (TIMINGCHECK (SETUP a (COND en (posedge ck)) (3:3:3)))))
";
    assert_eq!(
        run("sdf", tb, sdf),
        ["R y1 21000", "R y2 24000", "R y3 21000", "V tb.u2"]
    );
}
