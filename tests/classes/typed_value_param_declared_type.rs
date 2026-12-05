//! IEEE 1800-2023 §6.20.2, §8.25 (#1788): a class value parameter declared
//! with a data type converts its default and override values to the declared
//! width, two-state/four-state value set, and signing across object reads,
//! static methods, and class-scope reads.

#[test]
fn class_value_parameters_have_their_declared_types() {
    if !super::compiled_method_test_env::policies(&[("0", "1000"), ("1", "0")]) {
        return;
    }
    let src = include_str!("typed_value_param_declared_type.sv");
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let fails: Vec<&&str> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    assert!(fails.is_empty(), "failures: {fails:?}\nall output: {lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("ALL PASS (53 checks)")),
        "missing summary pass line: {lines:?}"
    );
}
