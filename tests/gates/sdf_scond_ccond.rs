//! IEEE 1497 `scond` / `ccond` with IEEE 1800-2023 §32.4.2: the conditions
//! of an SDF `SETUPHOLD` given by `(SCOND ...)` (the data event) and
//! `(CCOND ...)` (the reference event) must match the timing check's own
//! conditions before its limits are annotated. They were skipped, so a check
//! with another condition got the limit too.
use std::process::Command;

/// Annotate two instances of a cell whose check is `check` with setup limit
/// 5 under conditions `en` and `!en`; `d` changes 3 ns before the clock.
/// Returns the number of violations of each instance.
fn run(tag: &str, check: &str, cond: &str) -> String {
    let dir = std::env::temp_dir().join(format!("xezim_sdf_cond_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.v"),
        format!(
            "`timescale 1ns/1ps
module ffc(input clk, d, en);
  reg ntf; integer n = 0;
  specify {check} endspecify
  always @(ntf) n = n + 1;
endmodule
module t;
  reg clk = 0, d = 0, en = 1;
  ffc u1(clk, d, en);
  ffc u2(clk, d, en);
  initial $sdf_annotate(\"t.sdf\", t);
  initial begin #7 d = 1; #3 clk = 1; #10 $display(\"N %0d %0d\", u1.n, u2.n); $finish; end
endmodule
"
        ),
    )
    .unwrap();
    let cell = |inst: &str, c: &str| {
        format!(
            " (CELL (CELLTYPE \"ffc\") (INSTANCE {inst}) \
             (TIMINGCHECK (SETUPHOLD d (posedge clk) (5) (1) ({cond} {c}))))\n"
        )
    };
    std::fs::write(
        dir.join("t.sdf"),
        format!(
            "(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"t\") (TIMESCALE 1ns)\n{}{})\n",
            cell("u1", "en"),
            cell("u2", "!en")
        ),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "--no-cache", "-s", "t", "t.v"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find(|l| l.starts_with("N "))
        .unwrap_or_default()
        .to_string()
}

#[test]
fn scond_matches_the_condition_of_the_data_event() {
    assert_eq!(
        run("s", "$setuphold(posedge clk, d &&& en, 1, 1, ntf);", "SCOND"),
        "N 1 0"
    );
}

#[test]
fn ccond_matches_the_condition_of_the_reference_event() {
    assert_eq!(
        run("c", "$setuphold(posedge clk &&& en, d, 1, 1, ntf);", "CCOND"),
        "N 1 0"
    );
}
