//! IEEE 1497: an SDF file whose entries match nothing in the design leaves
//! every delay at its specify value. xezim only printed `annotated 0 signals`
//! and a count of unmatched entries, so a gate-level run with a wrong scope
//! or mismatched instance names looked annotated. It now warns when nothing
//! was annotated, and the unmatched-entry lines name the first entries.
use std::process::Command;

const CELLS: &str = "`timescale 1ns/1ps
module buf1(input A, output X);
  buf (X, A);
  specify (A => X) = (0.1, 0.1); endspecify
endmodule
module ff1(input D, input CK, output reg Q);
  always @(posedge CK) Q <= D;
  specify $setup(D, posedge CK, 0.1); endspecify
endmodule
module dut(input a, input ck, output x);
  wire n;
  buf1 u1(.A(a), .X(n));
  buf1 u2(.A(n), .X(x));
  ff1 f1(.D(n), .CK(ck), .Q());
endmodule
module tb;
  reg a = 0, ck = 0; wire x;
  dut d(.a(a), .ck(ck), .x(x));
  initial $sdf_annotate(\"t.sdf\", d);
  initial begin
    #10 a = 1;
    #2 $display(\"t12 x=%b\", x);
    #4 $display(\"t16 x=%b\", x);
    $finish;
  end
endmodule
";

const WARNING: &str = "Warning: SDF annotation applied no delays";

/// Run `tb` with an SDF file for `dut` whose entries are `body`.
fn run(tag: &str, body: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_sdf_none_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.v"), CELLS).unwrap();
    std::fs::write(
        dir.join("t.sdf"),
        format!(
            "(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"dut\") (DIVIDER .) (TIMESCALE 1ns)\n{body}\n)\n"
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

/// CELL entries for instances the design does not have: the run warns that
/// nothing was annotated and names the instances it looked for.
#[test]
fn cells_that_match_no_instance_warn_and_are_named() {
    let text = run(
        "cell",
        " (CELL (CELLTYPE \"buf1\") (INSTANCE top.u1) (DELAY (ABSOLUTE (IOPATH A X (3:3:3) (3:3:3)))))\n \
(CELL (CELLTYPE \"buf1\") (INSTANCE top.u2) (DELAY (ABSOLUTE (IOPATH A X (3:3:3) (3:3:3)))))",
    );
    assert!(text.contains(WARNING), "{text}");
    assert!(
        text.contains("2 CELL entries matched no instance: "),
        "{text}"
    );
    assert!(text.contains("top.u1 (buf1)") && text.contains("top.u2 (buf1)"), "{text}");
    assert!(text.contains("t12 x=1"), "{text}");
}

/// An entry whose instance exists but whose path does not: the warning, and
/// the unmatched path named.
#[test]
fn paths_that_match_nothing_warn_and_are_named() {
    let text = run(
        "path",
        " (CELL (CELLTYPE \"dut\") (INSTANCE) (DELAY (ABSOLUTE (INTERCONNECT u1.Y u2.B (3:3:3) (3:3:3)))))",
    );
    assert!(text.contains(WARNING), "{text}");
    assert!(text.contains("delay entries matched no path: "), "{text}");
    assert!(text.contains("u2.B"), "{text}");
}

/// Guard: a file that annotates a cell, and a file of timing checks alone,
/// give no warning; the annotated delay takes effect.
#[test]
fn annotated_and_timing_check_only_files_do_not_warn() {
    let text = run(
        "ok",
        " (CELL (CELLTYPE \"buf1\") (INSTANCE u2) (DELAY (ABSOLUTE (IOPATH A X (3:3:3) (3:3:3)))))",
    );
    assert!(!text.contains(WARNING), "{text}");
    assert!(text.contains("annotated 1 signals"), "{text}");
    assert!(text.contains("t12 x=0") && text.contains("t16 x=1"), "{text}");
    let text = run(
        "tc",
        " (CELL (CELLTYPE \"ff1\") (INSTANCE f1) (TIMINGCHECK (SETUP D (posedge CK) (1:1:1))))",
    );
    assert!(!text.contains(WARNING), "{text}");
}
