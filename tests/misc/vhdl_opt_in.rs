// Keep the opt-in boundary covered by the default suite too.
use std::process::Command;

#[test]
fn vhdl_inputs_options_and_artifacts_require_explicit_opt_in() {
    let root = std::env::temp_dir().join(format!("xezim-vhd-mode-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("top.sv"),
        r#"module top; initial $display("SV-OK"); endmodule"#,
    )
    .unwrap();
    std::fs::write(
        root.join("dut.VHDL"),
        r#"
entity dut is end entity;
architecture rtl of dut is
begin
    process begin report "VHDL-OK"; wait; end process;
end architecture;
"#,
    )
    .unwrap();
    std::fs::write(root.join("sources.f"), "dut.VHDL\n").unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_xezim"))
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap()
    };
    let denied = |args: &[&str]| {
        let out = run(args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("--ena-vhd"),
            "{args:?} {out:?}"
        );
    };
    for args in [
        &["dut.VHDL"][..],
        &["--compile", "dut.VHDL"],
        &["top.sv", "dut.VHDL"],
        &["-f", "sources.f"],
        &["--std=19", "top.sv"],
        &["--work=lib", "top.sv"],
        &["--assert-level=error", "top.sv"],
        &["--ieee-asserts=disable", "top.sv"],
    ] {
        denied(args);
    }
    for (args, marker) in [
        (&["top.sv"][..], "SV-OK"),
        (&["--ena-vhd", "top.sv"], "SV-OK"),
        (&["dut.VHDL", "--ena-vhd"], "VHDL-OK"),
        (&["--ena-vhd", "-f", "sources.f"], "VHDL-OK"),
        (
            &["--ena-vhd", "--compile", "-o", "dut.xz", "dut.VHDL"],
            "Elaboration successful",
        ),
        (&["--ena-vhd", "dut.xz"], "VHDL-OK"),
    ] {
        let out = run(args);
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains(marker),
            "{args:?} {out:?}"
        );
    }
    denied(&["dut.xz"]);
    denied(&["dut.VHDL"]);
    std::fs::remove_dir_all(root).unwrap();
}
