//! IEEE 1800-2023 §32.4.2: an SDF `TIMINGCHECK` entry sets the limits of the
//! checks of the instance it names, or of every instance of its cell type
//! with `INSTANCE *`. The checks are found by instance and by cell type, not
//! by a scan of the whole design for each entry.
use std::process::Command;

const SRC: &str = "`timescale 1ns/1ps
module ffa(input d, ck);
  specify $setup(d, posedge ck, 1); $hold(posedge ck, d, 1); endspecify
endmodule
module ffb(input d, ck);
  specify $setup(d, posedge ck, 1); endspecify
endmodule
module mid(input d, ck);
  ffa u(d, ck);
  ffb w(d, ck);
endmodule
module top(input d, ck);
  ffa a(d, ck);
  ffa b(d, ck);
  ffa c(d, ck);
  mid m(d, ck);
  for (genvar i = 0; i < 2; i++) begin : g
    ffa u(d, ck);
  end
endmodule
module tb;
  reg d = 0, ck = 0;
  top dut(d, ck);
  ANNOTATE
  initial begin
    #10 d = 1; #3 ck = 1; #2 d = 0; // setup time 3, hold time 2
    #10 $finish;
  end
endmodule
";

/// Annotate `dut` (or the design, with `--sdf`) and return the sorted
/// `<check> <instance>` of each violation, and the `[SDF]` summary.
fn run(tag: &str, cli: bool, cells: &[(&str, &str, &str)]) -> (Vec<String>, String) {
    let dir = std::env::temp_dir().join(format!("xezim_sdf_tci_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let annotate = if cli {
        ""
    } else {
        "initial $sdf_annotate(\"t.sdf\", dut);"
    };
    std::fs::write(dir.join("t.sv"), SRC.replace("ANNOTATE", annotate)).unwrap();
    let mut sdf = String::from(
        "(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"top\") (DIVIDER /) (TIMESCALE 1ns)\n",
    );
    for (cell, inst, checks) in cells {
        sdf += &format!("(CELL (CELLTYPE \"{cell}\") (INSTANCE {inst}) (TIMINGCHECK {checks}))\n");
    }
    sdf += ")\n";
    std::fs::write(dir.join("t.sdf"), sdf).unwrap();
    let mut args = vec!["--simulate", "--no-cache", "-s", "tb"];
    if cli {
        args.extend(["--sdf", "t.sdf"]);
    }
    args.push("t.sv");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(args)
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    let mut violations: Vec<String> = text
        .lines()
        .filter_map(|l| {
            let (check, rest) = l.split_once(" violation in ")?;
            let kind = check[check.find('$')?..].split('(').next()?;
            Some(format!("{kind} {}", rest.split(' ').next()?))
        })
        .collect();
    violations.sort();
    let summary = text
        .lines()
        .find(|l| l.contains("timing check(s)"))
        .unwrap_or_default()
        .trim()
        .to_string();
    (violations, summary)
}

/// Each entry reaches its own instance, at any depth, and no other one.
#[test]
fn an_entry_sets_the_limits_of_the_instance_it_names() {
    let (violations, summary) = run(
        "named",
        false,
        &[
            ("ffa", "a", "(SETUP d (posedge ck) (4))"),
            ("ffa", "b", "(HOLD d (posedge ck) (5))"),
            ("ffa", "m/u", "(SETUPHOLD d (posedge ck) (4) (5))"),
            ("ffa", "g\\[1\\]/u", "(SETUP d (posedge ck) (4))"),
            ("ffa", "c", "(WIDTH (posedge ck) (4))"),
            ("ffa", "nowhere", "(SETUP d (posedge ck) (4))"),
        ],
    );
    assert_eq!(
        violations,
        [
            "$hold tb.dut.b",
            "$hold tb.dut.m.u",
            "$setup tb.dut.a",
            "$setup tb.dut.g[1].u",
            "$setup tb.dut.m.u",
        ],
        "{summary}"
    );
    assert_eq!(
        summary,
        "[SDF] annotated 5 timing check(s); 1 TIMINGCHECK entries matched no check"
    );
}

/// `*` reaches every instance of its cell type only, and entries apply in
/// file order: a later one for a single instance replaces the limit.
#[test]
fn a_wildcard_and_a_named_entry_apply_in_file_order() {
    let all = ("ffa", "*", "(SETUP d (posedge ck) (4))");
    let one = ("ffa", "b", "(SETUP d (posedge ck) (2))");
    let rest = [
        "$setup tb.dut.a",
        "$setup tb.dut.c",
        "$setup tb.dut.g[0].u",
        "$setup tb.dut.g[1].u",
        "$setup tb.dut.m.u",
    ];
    assert_eq!(run("star1", false, &[all, one]).0, rest);
    let mut every = rest.to_vec();
    every.insert(1, "$setup tb.dut.b");
    assert_eq!(run("star2", false, &[one, all]).0, every);
}

/// `--sdf` finds the same instances.
#[test]
fn a_command_line_sdf_names_the_same_instances() {
    let (violations, summary) = run(
        "cli",
        true,
        &[
            ("ffa", "dut/a", "(SETUP d (posedge ck) (4))"),
            ("ffb", "dut/m/w", "(SETUP d (posedge ck) (4))"),
        ],
    );
    assert_eq!(
        violations,
        ["$setup tb.dut.a", "$setup tb.dut.m.w"],
        "{summary}"
    );
}
