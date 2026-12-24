//! IEEE 1800-2023 §32.4.1: an SDF `IOPATH` replaces the delay of the matching
//! specify path, whatever drives the output port. With the port an
//! `output reg` written by a procedure, the path delay is applied to the
//! connected signal of the parent; the SDF value was put on the variable
//! itself, so the output kept its specify delay while the log counted it as
//! annotated.
use std::process::Command;

/// Run flops with specify delays of `spec` under the SDF `body`, annotated
/// by `$sdf_annotate` or `--sdf`; the `R` lines in time order.
fn run(tag: &str, spec: &str, cli: bool, cells: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_sdf_oreg_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let annotate = if cli {
        ""
    } else {
        "initial $sdf_annotate(\"t.sdf\");"
    };
    std::fs::write(
        dir.join("t.v"),
        format!(
            "`timescale 1ns/1ps
module ffr(input cp, d, output reg q);
  always @(posedge cp) q <= d;
  specify (posedge cp => (q +: d)) = {spec}; endspecify
endmodule
module ffw(input cp, d, output q);
  reg r;
  always @(posedge cp) r <= d;
  buf (q, r);
  specify (posedge cp => (q +: d)) = {spec}; endspecify
endmodule
module tb;
  reg cp = 0, d = 0; wire a, b, w;
  ffr ua(cp, d, a);
  ffr ub(cp, d, b);
  ffw uw(cp, d, w);
  {annotate}
  always @(a) $display(\"R a=%b t=%0t\", a, $realtime);
  always @(b) $display(\"R b=%b t=%0t\", b, $realtime);
  always @(w) $display(\"R w=%b t=%0t\", w, $realtime);
  initial begin
    #5 cp = 1; #5 cp = 0; d = 1;
    #10 cp = 1; #10 cp = 0; d = 0;
    #10 cp = 1; #9 $finish;
  end
endmodule
"
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("t.sdf"),
        format!(
            "(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"tb\") (DIVIDER /) (TIMESCALE 1ns)\n{cells})\n"
        ),
    )
    .unwrap();
    let mut args = vec!["--simulate", "--no-cache", "-s", "tb"];
    if cli {
        args.extend(["--sdf", "t.sdf"]);
    }
    args.push("t.v");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(args)
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let mut lines: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        // The changes to and from 1; the first clock edge loads 0.
        .filter(|l| l.starts_with("R ") && !l.contains("=x ") && !l.ends_with("t=0"))
        .filter(|l| l.rsplit('=').next().unwrap().parse::<u64>().unwrap() >= 20000)
        .map(String::from)
        .collect();
    lines.sort();
    lines
}

fn iopath(cell: &str, inst: &str, rise: &str, fall: &str) -> String {
    format!(
        "(CELL (CELLTYPE \"{cell}\") (INSTANCE {inst}) (DELAY (ABSOLUTE \
         (IOPATH (posedge cp) q ({rise}) ({fall})))))\n"
    )
}

/// Each instance has its own rise and fall delay. 20 and 40 are the edges.
const EXPECTED: [&str; 6] = [
    "R a=0 t=41200",
    "R a=1 t=21500",
    "R b=0 t=42200",
    "R b=1 t=22500",
    "R w=0 t=41200",
    "R w=1 t=21500",
];

fn cells() -> String {
    iopath("ffr", "ua", "1.5", "1.2")
        + &iopath("ffr", "ub", "2.5", "2.2")
        + &iopath("ffw", "uw", "1.5", "1.2")
}

#[test]
fn sdf_annotate_delays_an_output_reg_with_a_zero_specify_delay() {
    assert_eq!(run("rt0", "0", false, &cells()), EXPECTED);
}

#[test]
fn sdf_annotate_replaces_the_specify_delay_of_an_output_reg() {
    assert_eq!(run("rt1", "0.3", false, &cells()), EXPECTED);
}

#[test]
fn a_command_line_sdf_delays_an_output_reg() {
    assert_eq!(run("cli0", "0", true, &cells()), EXPECTED);
    assert_eq!(run("cli1", "0.3", true, &cells()), EXPECTED);
}

/// An instance the SDF does not name keeps its specify delay.
#[test]
fn an_unannotated_output_reg_keeps_its_specify_delay() {
    let out = run("part", "0.3", false, &iopath("ffr", "ua", "1.5", "1.2"));
    assert_eq!(
        out,
        [
            "R a=0 t=41200",
            "R a=1 t=21500",
            "R b=0 t=40300",
            "R b=1 t=20300",
            "R w=0 t=40300",
            "R w=1 t=20300",
        ]
    );
}
