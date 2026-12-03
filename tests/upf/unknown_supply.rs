//! IEEE 1801 Annex G: `supply_on`, `supply_partial_on` and `supply_off`
//! return 0 when they fail. A path that names no supply net used to print
//! "Supply ... applied" and then a log line, and the run passed even with
//! `--error-exit`. It is now an `$error` that names the supply nets, and
//! nothing claims the supply was applied.
use std::process::Command;

const INTENT: &str = "set_design_top top\ncreate_power_domain PD -elements {u}\n\
create_supply_net VDD -domain PD\ncreate_supply_net VSS -domain PD\n\
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS\n";

fn run(tag: &str, body: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!("xezim_upf_unknown_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("top.sv");
    let intent = dir.join("root.upf");
    std::fs::write(
        &source,
        format!(
            "module leaf(output wire [3:0] q); assign q=4'h9; endmodule\n\
             module top;\n  import UPF::*;\n  wire [3:0] q; leaf u(q);\n  int r;\n\
             initial begin\n    void'(supply_on(\"VDD\",1.0)); void'(supply_on(\"VSS\",0.0));\n\
             {body}\n    #2 $display(\"DONE r=%0d q=%h\", r, q); $finish;\n  end\nendmodule\n"
        ),
    )
    .unwrap();
    std::fs::write(&intent, INTENT).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "--no-cache",
            "--error-exit",
            "-s",
            "top",
            "--upf",
        ])
        .arg(&intent)
        .arg(&source)
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    (output.status.success(), text)
}

/// The issue's case: `supply_off` of a misspelt net is an error, the power
/// state is unchanged and nothing says the supply was switched off.
#[test]
fn an_unknown_supply_path_is_an_error() {
    let (ok, text) = run("off", "    #2 r = supply_off(\"VDDX\");");
    assert!(!ok, "--error-exit should fail:\n{text}");
    assert!(
        text.contains("supply_off: no supply net is named 'VDDX'"),
        "{text}"
    );
    assert!(text.contains("Supply nets: VDD, VSS"), "{text}");
    assert!(!text.contains("Supply OFF applied on 'VDDX'"), "{text}");
    assert!(text.contains("DONE r=0 q=9"), "{text}");
}

/// `supply_on` and `supply_partial_on` report an unknown path the same way.
#[test]
fn every_supply_function_reports_an_unknown_path() {
    for (f, call) in [
        ("supply_on", "    #2 r = supply_on(\"/top/nope\", 1.0);"),
        (
            "supply_partial_on",
            "    #2 r = supply_partial_on(\"nope\", 0.5);",
        ),
    ] {
        let (ok, text) = run(f, call);
        assert!(!ok, "{f}: --error-exit should fail:\n{text}");
        assert!(
            text.contains(&format!("{f}: no supply net is named")),
            "{f}:\n{text}"
        );
        assert!(!text.contains("applied on '/top/nope'"), "{f}:\n{text}");
        assert!(!text.contains("applied on 'nope'"), "{f}:\n{text}");
        assert!(text.contains("DONE r=0 q=9"), "{f}:\n{text}");
    }
}

/// Guard: the slash, dotted and plain spellings of a known net still apply
/// it, return 1 and report no error.
#[test]
fn known_supply_paths_still_apply() {
    let (ok, text) = run(
        "known",
        "    #2 r = supply_off(\"/top/VDD\");\n    #2 if (q !== 4'bxxxx) $display(\"BAD off q=%h\", q);\n\
         \x20   r += supply_on(\"top.VDD\", 1.0);\n    #2 r += supply_partial_on(\"VDD\", 1.0);",
    );
    assert!(ok, "{text}");
    assert!(!text.contains("no supply net is named"), "{text}");
    assert!(!text.contains("BAD"), "{text}");
    assert!(text.contains("Supply OFF applied on '/top/VDD'"), "{text}");
    assert!(text.contains("DONE r=3 q=9"), "{text}");
}
