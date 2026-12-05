//! IEEE 1800-2023 §6.16, §6.18, §8.25, §21.2.1.7 (#1793): a class property
//! declared through a `typedef` of `string` (module, package, class-local,
//! chained, or collection typedef) or typed by a class type parameter bound to
//! `string` behaves as a string for `%s`, ordering, concatenation, `%p`, and
//! character selection, while non-string bindings remain integral.

#[test]
fn typedef_and_type_parameter_string_properties_are_strings() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let src = include_str!("typedef_string_prop.sv");
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let fails: Vec<&&str> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    let passes = lines.iter().filter(|l| l.starts_with("PASS")).count();
    assert!(fails.is_empty(), "failures: {fails:?}\nall output: {lines:?}");
    assert_eq!(passes, 73, "expected 73 PASS lines, got {passes}: {lines:?}");
}
