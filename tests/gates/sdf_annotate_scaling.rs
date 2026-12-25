//! IEEE 1800-2023 §32.9: `$sdf_annotate`'s `scale_factors` ("min:typ:max"
//! multipliers) and `scale_type` (Table 32-6: `FROM_MTM`, the default,
//! scales each value by its own factor; `FROM_MINIMUM`, `FROM_TYPICAL` and
//! `FROM_MAXIMUM` build all three values from that one) apply before
//! `mtm_spec` picks the value, and `log_file` gets an entry for each
//! annotation. All three arguments were ignored.
use std::process::Command;

/// Annotate `u1`'s IOPATH `(1:2:3)` with `args` after the scope argument and
/// return the time `y` rises after `a` rises at 10, plus the log file.
fn run(tag: &str, args: &str) -> (String, Option<String>) {
    let dir = std::env::temp_dir().join(format!("xezim_sdf_scale_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.v"),
        format!(
            "`timescale 1ns/1ps
module buf1(input a, output y);
  buf (y, a);
  specify (a => y) = (1, 1); endspecify
endmodule
module tb;
  reg a = 0; wire y;
  buf1 u1(a, y);
  initial $sdf_annotate(\"t.sdf\", u1{args});
  always @(posedge y) $display(\"R rise=%0d\", $time);
  initial begin #10 a = 1; #30 $finish; end
endmodule
"
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("t.sdf"),
        "(DELAYFILE (SDFVERSION \"3.0\") (DESIGN \"tb\") (TIMESCALE 1ns)\n \
         (CELL (CELLTYPE \"buf1\") (INSTANCE) \
         (DELAY (ABSOLUTE (IOPATH a y (1:2:3) (1:2:3))))))\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "--no-cache", "-s", "tb", "t.v"])
        .output()
        .unwrap();
    let log = std::fs::read_to_string(dir.join("t.log")).ok();
    std::fs::remove_dir_all(dir).unwrap();
    let out = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    let rise = out
        .lines()
        .filter(|l| l.trim_start().starts_with("R ") || l.contains("Warning"))
        .map(|l| l.trim().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    (rise, log)
}

#[test]
fn without_scale_factors_the_selected_value_is_annotated() {
    assert_eq!(run("none", ", \"\", \"\", \"TYPICAL\"").0, "R rise=12");
}

#[test]
fn from_mtm_scales_each_value_by_its_own_factor() {
    let args = |mtm: &str| format!(", \"\", \"\", \"{mtm}\", \"2:3:4\", \"FROM_MTM\"");
    assert_eq!(run("mtm_typ", &args("TYPICAL")).0, "R rise=16");
    assert_eq!(run("mtm_max", &args("MAXIMUM")).0, "R rise=22");
    assert_eq!(run("mtm_min", &args("MINIMUM")).0, "R rise=12");
    // FROM_MTM is the default scale_type.
    assert_eq!(
        run("mtm_dflt", ", \"\", \"\", \"MAXIMUM\", \"2:3:4\"").0,
        "R rise=22"
    );
}

#[test]
fn from_one_value_builds_all_three_from_it() {
    // FROM_TYPICAL: min = 2*2, typ = 2*3, max = 2*4.
    let typ = |mtm: &str| format!(", \"\", \"\", \"{mtm}\", \"2:3:4\", \"FROM_TYPICAL\"");
    assert_eq!(run("typ_min", &typ("MINIMUM")).0, "R rise=14");
    assert_eq!(run("typ_max", &typ("MAXIMUM")).0, "R rise=18");
    // FROM_MINIMUM / FROM_MAXIMUM take the min (1) / max (3) value.
    assert_eq!(
        run(
            "from_min",
            ", \"\", \"\", \"MAXIMUM\", \"1:1:5\", \"FROM_MINIMUM\""
        )
        .0,
        "R rise=15"
    );
    assert_eq!(
        run(
            "from_max",
            ", \"\", \"\", \"MINIMUM\", \"2:1:1\", \"FROM_MAXIMUM\""
        )
        .0,
        "R rise=16"
    );
    // §32.9 Table 32-6: omitted scale_factors defaults to "1.0:1.0:1.0", so
    // FROM_MINIMUM with mtm_spec MAXIMUM still selects min (1 * 1.0 = 1).
    assert_eq!(
        run("from_min_default_factors", ", \"\", \"\", \"MAXIMUM\", \"\", \"FROM_MINIMUM\"").0,
        "R rise=11"
    );
}

#[test]
fn a_malformed_scale_argument_is_reported_and_ignored() {
    let (out, _) = run(
        "bad",
        ", \"\", \"\", \"TYPICAL\", \"2:x\", \"FROM_NOWHERE\"",
    );
    assert!(out.contains("R rise=12"), "{out}");
    assert!(out.contains("scale_factors"), "{out}");
    assert!(out.contains("scale_type"), "{out}");
}

#[test]
fn the_log_file_gets_an_entry_for_each_annotation() {
    let (out, log) = run("log", ", \"\", \"t.log\", \"TYPICAL\", \"2:3:4\"");
    assert_eq!(out, "R rise=16");
    let log = log.expect("no log file written");
    let entries: Vec<&str> = log.lines().filter(|l| l.contains("IOPATH")).collect();
    assert_eq!(entries.len(), 1, "{log}");
    assert!(
        entries[0].contains("u1") && entries[0].contains('6'),
        "{log}"
    );
}

/// §32.9: `MTM_SPEC`, `SCALE_FACTORS` and `SCALE_TYPE` of the configuration
/// file hold unless the call gives the argument.
#[test]
fn the_configuration_file_gives_the_arguments_the_call_leaves_out() {
    let cfg = std::env::temp_dir().join(format!("xezim_sdf_{}.cfg", std::process::id()));
    std::fs::write(
        &cfg,
        "// selection\nMTM_SPEC = MAXIMUM;\nSCALE_FACTORS = \"2:3:4\"; SCALE_TYPE = FROM_MINIMUM;\n",
    )
    .unwrap();
    let args = |rest: &str| format!(", \"{}\"{rest}", cfg.display());
    // 1 * 4, 1 * 2, and 3 * 4 with the arguments' own keywords.
    assert_eq!(run("cfg", &args("")).0, "R rise=14");
    assert_eq!(run("cfg_mtm", &args(", , \"MINIMUM\"")).0, "R rise=12");
    assert_eq!(
        run("cfg_type", &args(", \"\", \"\", \"\", \"FROM_MTM\"")).0,
        "R rise=22"
    );
    std::fs::remove_file(&cfg).unwrap();
    let out = run("cfg_none", ", \"no_such.cfg\"").0;
    assert!(out.contains("no_such.cfg") && out.contains("R rise=12"), "{out}");
}
