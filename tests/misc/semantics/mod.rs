//! Language regressions grouped by the behavior under test.
mod clocks;
mod collections;
mod constraints;
mod method_arguments;
mod method_modes;
mod package_constants;
mod scalar_values;

fn output(sv: &str) -> Vec<String> {
    xezim::simulate(sv, 1_000)
        .unwrap()
        .output
        .iter()
        .map(|o| o.message.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}
