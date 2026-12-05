//! IEEE 1800-2023 §7.2.2, §7.6 (#1789): a whole-struct blocking assignment to
//! an element of a class property's fixed array of structs copies all unpacked
//! array members (including 4-state vectors, signed bytes, reals, strings,
//! enums, nested structs, and call results) as well as scalar members.

#[test]
fn copy_array_member_into_class_struct_element() {
    if !super::compiled_method_test_env::policies(&[("0", "1000")]) {
        return;
    }
    for (label, src) in [
        ("repro", include_str!("class_struct_element_array_member_copy.sv")),
        (
            "member_types",
            include_str!("class_struct_element_array_member_types.sv"),
        ),
    ] {
        let sim = xezim::simulate(src, 1000).expect("simulate");
        let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
        let fails: Vec<&&str> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
        assert!(
            fails.is_empty(),
            "{label} failures: {fails:?}\nall output: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| *l == "PASS all checks"),
            "{label}: missing summary pass line: {lines:?}"
        );
    }
}
