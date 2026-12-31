//! Output helpers shared by integration suites. Keep the original line order
//! and whitespace unless the helper explicitly requests a transformation.
#![allow(dead_code)] // Each test binary uses a different subset.

use xezim::compiler::Simulator;

pub(crate) fn messages(sim: &Simulator) -> Vec<String> {
    sim.output.iter().map(|o| o.message.clone()).collect()
}

pub(crate) fn trimmed_messages(sim: &Simulator) -> Vec<String> {
    sim.output
        .iter()
        .map(|o| o.message.trim().to_owned())
        .collect()
}

pub(crate) fn tagged_messages(sim: &Simulator) -> Vec<String> {
    sim.output
        .iter()
        .map(|o| o.message.trim_end())
        .filter(|line| line.starts_with("T|"))
        .map(str::to_owned)
        .collect()
}

#[track_caller]
pub(crate) fn run_messages(src: &str) -> Vec<String> {
    messages(&xezim::simulate(src, 1_000).expect("simulate failed"))
}

#[track_caller]
pub(crate) fn shown(src: &str, prefixes: &[&str]) -> Vec<String> {
    run_messages(src)
        .into_iter()
        .filter(|line| prefixes.iter().any(|p| line.starts_with(p)))
        .collect()
}

#[track_caller]
pub(crate) fn tagged(src: &str) -> Vec<String> {
    shown(src, &["T|"])
}

#[track_caller]
pub(crate) fn sorted_tagged(src: &str) -> Vec<String> {
    let mut lines = tagged(src);
    lines.sort();
    lines
}

#[track_caller]
pub(crate) fn tagged_payloads(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_owned)
        .collect()
}

#[track_caller]
pub(crate) fn notes(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 1_000_000).expect("simulate failed");
    sim.output
        .iter()
        .map(|o| o.message.trim())
        .filter(|line| line.starts_with("NOTE:"))
        .map(str::to_owned)
        .collect()
}
