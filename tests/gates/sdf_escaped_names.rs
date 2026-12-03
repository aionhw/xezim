//! SDF escapes: a backslash makes the next character part of the name
//! (IEEE 1497), so `g\.u\[0\]\.b` names the escaped identifier `\g.u[0].b `
//! that flattened netlists use for every cell. Under `(DIVIDER .)`, the
//! usual divider, the backslashes were kept, so the CELL matched no
//! instance and its INTERCONNECT matched no path: a gate-level run with
//! such a netlist kept no delays on those cells. `(DIVIDER /)` worked.
use std::process::Command;

const CELLS: &str = "`timescale 1ns/1ps
module buf1(input A, output X);
  buf (X, A);
  specify (A => X) = (0.1, 0.1); endspecify
endmodule
module dut(input a, output x);
  wire n;
  buf1 u1(.A(a), .X(n));
  buf1 \\g.u[0].b (.A(n), .X(x));
endmodule
module tb;
  reg a = 0; wire x;
  dut d(.a(a), .x(x));
  initial $sdf_annotate(\"t.sdf\", d);
  initial begin
    #10 a = 1;
    #2 $display(\"t12 x=%b\", x);
    #2 $display(\"t14 x=%b\", x);
    #4 $display(\"t18 x=%b\", x);
    $finish;
  end
endmodule
";

/// Run `tb` with an SDF file for `dut` whose divider is `div` and whose
/// entries are `body` (`{d}` stands for the divider).
fn run(tag: &str, div: char, body: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_sdf_esc_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.v"), CELLS).unwrap();
    std::fs::write(
        dir.join("t.sdf"),
        format!(
            "(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"dut\") (DIVIDER {div}) (TIMESCALE 1ns)\n{}\n)\n",
            body.replace("{d}", &div.to_string())
        ),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "--no-cache", "-s", "tb", "t.v"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr)
}

const IOPATH: &str = " (CELL (CELLTYPE \"buf1\") (INSTANCE g\\.u\\[0\\]\\.b) \
(DELAY (ABSOLUTE (IOPATH A X (3:3:3) (3:3:3)))))";
const INTERCONNECT: &str = " (CELL (CELLTYPE \"dut\") (INSTANCE) \
(DELAY (ABSOLUTE (INTERCONNECT u1{d}X g\\.u\\[0\\]\\.b{d}A (3:3:3) (3:3:3)))))";

/// The issue's case: a CELL for an escaped instance under `(DIVIDER .)`
/// annotates the cell's IOPATH.
#[test]
fn an_escaped_cell_instance_is_annotated() {
    let text = run("iopath", '.', IOPATH);
    assert!(!text.contains("matched no instance"), "{text}");
    assert!(text.contains("t12 x=0"), "{text}");
    assert!(text.contains("t14 x=1"), "{text}");
}

/// An INTERCONNECT that ends on a pin of an escaped instance is applied.
#[test]
fn an_interconnect_to_an_escaped_instance_is_annotated() {
    let text = run("interconnect", '.', INTERCONNECT);
    assert!(!text.contains("matched no path"), "{text}");
    assert!(text.contains("t12 x=0"), "{text}");
    assert!(text.contains("t14 x=1"), "{text}");
}

/// Guard: `(DIVIDER /)` gives the same delays, and without the SDF the
/// cells keep their specify delays.
#[test]
fn slash_divider_and_unannotated_runs_are_unchanged() {
    for (tag, body) in [("iopath_slash", IOPATH), ("ic_slash", INTERCONNECT)] {
        let text = run(tag, '/', body);
        assert!(!text.contains("matched no"), "{tag}:\n{text}");
        assert!(text.contains("t12 x=0"), "{tag}:\n{text}");
        assert!(text.contains("t14 x=1"), "{tag}:\n{text}");
    }
    let text = run("none", '.', "");
    assert!(text.contains("t12 x=1"), "{text}");
    assert!(text.contains("t18 x=1"), "{text}");
}
