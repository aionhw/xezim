//! IEEE 1800-2023 §30.7.3, §32.4.1 (Table 32-1): SDF `PATHPULSE` and
//! `PATHPULSEPERCENT` annotate the reject and error limits of module paths,
//! over the `PATHPULSE$` values and the pulse options. Both were skipped, so
//! a pulse shorter than the path delay was always rejected.
use std::process::Command;

/// Annotate `u1`'s 5 ns path `a => y` with `entries`, pulse `a` high for
/// `width` ns at 10, and return what `y` does.
fn run(tag: &str, entries: &str, width: u32) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_sdf_pulse_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.v"),
        format!(
            "`timescale 1ns/1ps
module buf5(input a, output y);
  buf (y, a);
  specify (a => y) = (5, 5); endspecify
endmodule
module tb;
  reg a = 0; wire y;
  buf5 u1(a, y);
  initial $sdf_annotate(\"t.sdf\", tb);
  always @(y) if ($time > 5) $display(\"Y %0d %b\", $time, y);
  initial begin #10 a = 1; #{width} a = 0; #20 $finish; end
endmodule
"
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("t.sdf"),
        format!(
            "(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"tb\") (TIMESCALE 1ns)\n \
             (CELL (CELLTYPE \"buf5\") (INSTANCE u1) \
             (DELAY (ABSOLUTE (IOPATH a y (5) (5)) {entries}))))\n"
        ),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "--no-cache", "-s", "tb", "t.v"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let out = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    out.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("Y ") || l.contains("not annotated"))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_pulse_at_least_the_error_limit_passes() {
    assert_eq!(run("pass", "(PATHPULSE a y (1) (2))", 4), ["Y 15 1", "Y 19 0"]);
}

#[test]
fn a_pulse_between_the_limits_shows_as_x() {
    assert_eq!(run("x", "(PATHPULSE a y (1) (3))", 2), ["Y 15 x", "Y 17 0"]);
}

#[test]
fn a_pulse_below_the_reject_limit_is_dropped() {
    assert_eq!(run("drop", "(PATHPULSE (3))", 2), Vec::<String>::new());
}

#[test]
fn percent_limits_are_shares_of_the_path_delay() {
    // 20% and 40% of 5 ns: 1 ns and 2 ns.
    assert_eq!(
        run("pct", "(PATHPULSEPERCENT a y (20) (40))", 4),
        ["Y 15 1", "Y 19 0"]
    );
}

#[test]
fn without_limits_the_pulse_is_filtered_by_the_delay() {
    assert_eq!(run("none", "", 4), Vec::<String>::new());
}
