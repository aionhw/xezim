use std::path::Path;
use std::process::Command;

/// Pure-SystemVerilog self-test (§14.3, §14.13, §25.9): a compiled class
/// method reading a clocking-block input through an object-held virtual
/// interface (`m_cfg.vif.cb.a`, directly and inside a conditional expression)
/// must compile without `method_receiver_field` fallback and return the
/// clocking-sampled value rather than the live interface signal.
#[test]
fn compiled_vif_clocking_input() {
    let test_file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/classes/compiled_vif_clocking_input.sv");
    assert!(
        test_file.exists(),
        "Test file not found: {}",
        test_file.display()
    );
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .env("XEZIM_FALLBACK_SITES", "1")
        .arg("--simulate")
        .arg("-s")
        .arg("top")
        .arg(test_file.to_str().unwrap())
        .output()
        .expect("Failed to execute xezim");
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success(),
        "xezim exited with non-zero status:\n{combined}"
    );
    assert!(
        !combined.contains("Parse errors"),
        "Parse error:\n{combined}"
    );
    assert!(
        combined.contains("runs-compiled scope=monitor.run"),
        "compiled_vif_clocking_input: monitor.run did not compile:\n{combined}"
    );
    assert!(
        !combined.contains("reason=method_receiver_field"),
        "compiled_vif_clocking_input: unexpected method_receiver_field fallback:\n{combined}"
    );
    assert!(
        !combined.contains("compile-fail scope=monitor.run")
            && !combined.contains("plan-decline reason=monitor.run"),
        "compiled_vif_clocking_input: monitor.run declined to compile:\n{combined}"
    );
    assert!(
        !combined.contains("TAG_FAIL"),
        "compiled_vif_clocking_input failed:\n{combined}"
    );
    assert!(
        combined.contains("TAG_PASS"),
        "compiled_vif_clocking_input: no TAG_PASS.\nOutput:\n{combined}"
    );
}
