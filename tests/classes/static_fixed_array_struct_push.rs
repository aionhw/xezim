//! IEEE 1800-2023 §7.10.2, §8.9 (#1790): `push_back`, `push_front`, and
//! `insert` of an element of a static class fixed array of structs copy every
//! member from the declaring class's static store key rather than pushing zeros.

#[test]
fn push_static_fixed_array_struct_element() {
    if !super::compiled_method_test_env::policies(&[("0", "1000")]) {
        return;
    }
    let src = include_str!("static_fixed_array_struct_push.sv");
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let fails: Vec<&&str> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    assert!(fails.is_empty(), "failures: {fails:?}\nall output: {lines:?}");
    assert!(
        lines.iter().any(|l| *l == "PASS all checks"),
        "missing summary pass line: {lines:?}"
    );
}
