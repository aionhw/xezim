//! IEEE 1800 §8.4/§8.15-§8.26: issue #3096, the full reported reproducer.
//! A generic class extending its own type parameter
//! (`class Cn #(type T = Leaf, int N = 1) extends T`) has as many parent
//! levels as it has specializations: property copies, constructors, static
//! slots and `$cast` destinations must all resolve per level. S1..S33 and
//! C-01..C-205.

#[test]
fn class_specialization_levels_3096() {
    let sim = xezim::simulate(
        include_str!("../issue_cases/class_spec_levels_3096.sv"),
        100_000,
    )
    .expect("simulate");
    let lines: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(lines.contains(&"TEST_PASS"), "{lines:?}");
    assert!(!lines.iter().any(|s| s.starts_with("FAIL")), "{lines:?}");
}
