//! Exact, ordered comparisons for short, self-finishing simulations.
#[track_caller]
pub(super) fn check(src: &str, expected: &[&str]) {
    let sim = xezim::simulate(src, 1_000).expect("simulate");
    let got: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(got, expected);
}
