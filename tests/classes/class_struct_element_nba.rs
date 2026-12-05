//! IEEE 1800-2023 §10.4.2, §7.2.2 (#1791): a nonblocking assignment of a whole
//! struct to an element of a class property's fixed array (or static fixed
//! array) of structs freezes LHS indices and evaluates every source leaf at
//! scheduling time, updating every member in the NBA region.

#[test]
fn nba_struct_into_class_struct_element() {
    if !super::compiled_method_test_env::policies(&[("0", "1000")]) {
        return;
    }
    let src = include_str!("class_struct_element_nba.sv");
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let fails: Vec<&&str> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    assert!(fails.is_empty(), "failures: {fails:?}\nall output: {lines:?}");
    assert!(
        lines.iter().any(|l| *l == "PASS all checks"),
        "missing summary pass line: {lines:?}"
    );
}
