/// IEEE 1800-2023 §§7.4.1, 8.9, 26.3. A package cell and a same-named
/// class static keep their own packed dimensions, including on the first
/// compiled call. Use a child process so tier settings stay local.
#[test]
fn scoped_packed_cells_keep_element_width() {
    let cases = [
        ("pkg_qualified_packed_param_2852.sv", "TEST_PASS"),
        ("packed_calls.sv", "bytes 11 81 56 1182"),
        ("packed_method_formals.sv", "DONE"),
    ];
    check_method_modes(&cases);
}

/// IEEE 1800-2023 §§6.24.2, 7.12.2, 11.4.11, 11.5.1, 23.9, 26.3.
#[test]
fn qualified_selects_and_method_scope() {
    check_method_modes(&[
        ("qualified_selects.sv", "DONE"),
        ("method_scope.sv", "DONE"),
        ("nested_formals.sv", "DONE"),
    ]);
}

#[test]
fn packed_type_argument_3241() {
    check_method_modes(&[("packed_type_argument.sv", "DONE")]);
}

#[test]
fn lexical_package_calls_3199() {
    check_method_modes(&[("package_call_scope.sv", "DONE")]);
}

fn check_method_modes(cases: &[(&str, &str)]) {
    for &(file, row) in cases {
        for mode in ["0", "1"] {
            let result = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
                .args(["--no-cache", "-s", "top"])
                .arg(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("tests/issue_cases")
                        .join(file),
                )
                .env("XEZIM_COMPILE_METHODS", mode)
                .env("XEZIM_METHOD_TIER", "0")
                .output()
                .expect("run method fixture");
            let text = String::from_utf8_lossy(&result.stdout);
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert!(
                result.status.success()
                    && !text.contains("[error]")
                    && !stderr.contains("[error]")
                    && text.lines().any(|l| l.trim() == row)
                    && !text.contains("FAIL"),
                "{file}, XEZIM_COMPILE_METHODS={mode}: {text}{}",
                stderr
            );
        }
    }
}
