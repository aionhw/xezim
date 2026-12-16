//! IEEE 1800-2023 §32.4.4 (Table 32-3) and §32.4.1 (Table 32-1): SDF `PORT`
//! and `NETDELAY` annotate an interconnect delay to a load port from every
//! source on its net, and `(DEVICE port ...)` delays every specify path into
//! that output (or, with none, the primitive driving it). All three were
//! skipped without a word, as is still every construct xezim does not
//! annotate; those are now named in a warning.
use std::process::Command;

const CELLS: &str = "`timescale 1ns/1ps
module path1(input a, output y);
  buf (y, a);
  specify (a => y) = (1, 1); endspecify
endmodule
module nopath(input a, output y);
  buf (y, a);
endmodule
module tb;
  reg a = 0; wire yp, yn;
  path1 up(a, yp);
  nopath un(a, yn);
  initial $sdf_annotate(\"t.sdf\");
  always @(yp) $display(\"R yp=%b t=%0t\", yp, $time);
  always @(yn) $display(\"R yn=%b t=%0t\", yn, $time);
  initial begin #10 a = 1; #20 $finish; end
endmodule
";

/// Run `tb` with an SDF file (version `version`) whose DELAY entries for the
/// instance `inst` of `cell` are `body`; the `R` lines and the warnings.
fn run(tag: &str, version: &str, cell: &str, inst: &str, body: &str) -> (Vec<String>, String) {
    let dir = std::env::temp_dir().join(format!("xezim_sdf_pdn_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.v"), CELLS).unwrap();
    std::fs::write(
        dir.join("t.sdf"),
        format!(
            "(DELAYFILE (SDFVERSION \"{version}\") (DESIGN \"tb\") (TIMESCALE 1ns)\n\
             (CELL (CELLTYPE \"{cell}\") (INSTANCE {inst}) (DELAY (ABSOLUTE {body}))))\n"
        ),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "--no-cache", "-s", "tb", "t.v"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines: Vec<String> = stdout
        .lines()
        .map(str::trim)
        // The rising edge after `a = 1` at t=10; `%t` prints in the 1ps precision.
        .filter(|l| l.starts_with("R ") && l.contains("=1 "))
        .map(String::from)
        .collect();
    lines.sort();
    let warnings = String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|l| l.starts_with("Warning"))
        .collect::<Vec<_>>()
        .join("\n");
    (lines, warnings)
}

/// A port delay of 4 on `up.a` adds to the 1 of the path: `yp` at 15.
#[test]
fn a_port_delay_delays_the_load_port() {
    let (lines, warnings) = run("port", "3.0", "path1", "up", "(PORT a (4:4:4))");
    assert_eq!(lines, ["R yn=1 t=10000", "R yp=1 t=15000"], "{warnings}");
    assert_eq!(warnings, "");
}

/// NETDELAY (SDF 4.0) to a port is an interconnect delay to that port.
#[test]
fn a_netdelay_to_a_port_delays_the_port() {
    let (lines, warnings) = run("net", "4.0", "path1", "up", "(NETDELAY a (3:3:3))");
    assert_eq!(lines, ["R yn=1 t=10000", "R yp=1 t=14000"], "{warnings}");
    assert_eq!(warnings, "");
}

/// DEVICE on an output with a specify path replaces the path's delay.
#[test]
fn a_device_delay_sets_every_path_into_the_output() {
    let (lines, warnings) = run("devp", "3.0", "path1", "up", "(DEVICE y (3:3:3))");
    assert_eq!(lines, ["R yn=1 t=10000", "R yp=1 t=13000"], "{warnings}");
    assert_eq!(warnings, "");
}

/// DEVICE on an output with no specify path delays its primitive.
#[test]
fn a_device_delay_without_a_path_delays_the_driver() {
    let (lines, warnings) = run("devn", "3.0", "nopath", "un", "(DEVICE y (3:3:3))");
    assert_eq!(lines, ["R yn=1 t=13000", "R yp=1 t=11000"], "{warnings}");
    assert_eq!(warnings, "");
}

/// A construct xezim reads and does not annotate is named in a warning.
#[test]
fn a_construct_not_annotated_is_named() {
    let (lines, warnings) =
        run("pp", "3.0", "path1", "up", "(IOPATH a y (2:2:2)) (PATHPULSE a y (1) (2))");
    assert_eq!(lines, ["R yn=1 t=10000", "R yp=1 t=12000"]);
    assert_eq!(warnings, "Warning: SDF constructs not annotated: PATHPULSE");
}
