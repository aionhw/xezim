//! IEEE 1801 Annex G (xezim-core#326): an unknown supply path passed to
//! `supply_on`, `supply_partial_on` or `supply_off` emits `$error` naming the
//! function, the path and the known supply nets, returns 0, does not print a
//! "Supply ... applied" line for that path, and fails the run under
//! `--error-exit`, while valid `/top/VDD`, `top.VDD` and `VDD` spellings work.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn unknown_supply_path_is_error_and_fails_with_error_exit() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("upf_unknown_supply_326");
    std::fs::create_dir_all(&dir).unwrap();
    let upf = dir.join("root.upf");
    let sv = dir.join("top.sv");
    std::fs::write(
        &upf,
        "\
set_design_top top
create_power_domain PD -elements {.}
create_supply_net VDD -domain PD
create_supply_net VSS -domain PD
set_domain_supply_net PD -primary_power_net VDD -primary_ground_net VSS
",
    )
    .unwrap();
    std::fs::write(
        &sv,
        "\
module leaf(output wire [3:0] q); assign q=4'h9; endmodule
module top;
  import UPF::*;
  wire [3:0] q; leaf u(q);
  initial begin
    int r1, r2, r3, ok1, ok2, ok3;
    ok1 = supply_on(\"/top/VDD\", 1.0);
    ok2 = supply_on(\"top.VSS\", 0.0);
    ok3 = supply_on(\"VDD\", 1.0);
    #2;
    r1 = supply_off(\"VDDX\");
    r2 = supply_on(\"NO_SUCH\", 1.0);
    r3 = supply_partial_on(\"BAD_NET\", 0.5);
    #2 $display(\"ok=%0d,%0d,%0d r=%0d,%0d,%0d q=%h\", ok1, ok2, ok3, r1, r2, r3, q);
    $finish;
  end
endmodule
",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            "--simulate",
            "--error-exit",
            "-s",
            "top",
            "--no-cache",
            "--upf",
            upf.to_str().unwrap(),
            sv.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));

    assert!(
        !output.status.success(),
        "--error-exit must fail on unknown supply path:\n{text}"
    );
    assert!(
        text.contains("ok=1,1,1 r=0,0,0 q=9"),
        "known spellings should succeed and unknown return 0:\n{text}"
    );
    for want in [
        "[UPF] supply_off: unknown supply 'VDDX' (known supplies:",
        "[UPF] supply_on: unknown supply 'NO_SUCH' (known supplies:",
        "[UPF] supply_partial_on: unknown supply 'BAD_NET' (known supplies:",
    ] {
        assert!(text.contains(want), "missing `{want}`:\n{text}");
    }
    for forbid in [
        "Supply OFF applied on 'VDDX'",
        "Supply ON applied on 'NO_SUCH'",
        "Supply PARTIAL_ON applied on 'BAD_NET'",
    ] {
        assert!(!text.contains(forbid), "unexpected `{forbid}`:\n{text}");
    }
}
