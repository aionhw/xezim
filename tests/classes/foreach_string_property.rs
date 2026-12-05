//! IEEE 1800-2023 §12.7.3, §6.16 (#1794): `foreach (h.s[i])` over a scalar
//! `string` class property reached through a handle, handle chain, element of
//! a handle collection, inherited property, static property (`C::st`), or
//! typedef/type-parameter string property iterates characters `0 .. len-1`,
//! both synchronously and when the loop body suspends.

#[test]
fn foreach_over_string_class_property_walks_characters() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    for (label, src, expected_passes) in [
        ("shapes", include_str!("foreach_string_property.sv"), 33usize),
        (
            "typedef_props",
            include_str!("foreach_string_typedef_property.sv"),
            8usize,
        ),
    ] {
        let sim = xezim::simulate(src, 1000).expect("simulate");
        let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
        let fails: Vec<&&str> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
        let passes = lines.iter().filter(|l| l.starts_with("PASS")).count();
        assert!(
            fails.is_empty(),
            "{label} failures: {fails:?}\nall output: {lines:?}"
        );
        assert_eq!(
            passes, expected_passes,
            "{label}: expected {expected_passes} PASS lines, got {passes}: {lines:?}"
        );
    }
}
